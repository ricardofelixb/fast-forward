use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{CStr, CString, OsStr},
    io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, PoisonError, mpsc},
    thread,
};

use clack_extensions::preset_discovery::prelude::*;
use clack_host::prelude::HostError;

use crate::{ClapError, Entry, discovery, owner};

/// Display metadata for one discovered preset.
#[derive(Debug, PartialEq, Eq)]
pub struct Preset {
    /// Display name.
    pub name: String,
    /// Unique reference within this plugin.
    pub reference: String,
    /// Folder relative to the declared location, first feature, or empty string.
    pub category: String,
    /// Soundpack name or declared location name.
    pub collection: String,
    /// File path or `plugin` for presets built into the plugin.
    pub location: String,
    /// Features declared by the provider.
    pub features: Vec<String>,
    /// Whether the provider marks this as factory content.
    pub factory: bool,
    /// Whether the provider marks this as user content.
    pub user: bool,
}

/// A finished scan of a plugin's providers.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PresetIndex {
    /// Presets in category, name and reference order.
    pub presets: Vec<Preset>,
    /// Provider and metadata errors encountered during discovery.
    pub skipped: usize,
}

/// Status of a plugin's process-wide preset index.
#[derive(Debug)]
pub enum PresetStatus {
    /// The entry has no preset discovery factory.
    Unsupported,
    /// The scan has been queued or is in progress.
    Pending,
    /// The scan finished, possibly with no presets.
    Complete(Arc<PresetIndex>),
}

type Job = OnceLock<Result<Arc<PresetIndex>, String>>;
static CACHE: Mutex<Cache> = Mutex::new(Cache {
    jobs: BTreeMap::new(),
    send: None,
});

struct Scan(String, PathBuf, Arc<Job>);
struct Cache {
    jobs: BTreeMap<String, Option<Arc<Job>>>,
    send: Option<mpsc::Sender<Scan>>,
}

/// Starts or reads the preset index for an installed plugin ID. Call from the control thread.
/// With `no_wait`, a newly queued scan immediately reports [`PresetStatus::Pending`].
///
/// # Errors
/// Returns an error if the plugin cannot be resolved or the preset worker fails.
pub fn preset_index(id: &str, no_wait: bool) -> Result<PresetStatus, ClapError> {
    let (job, queued) = CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .request(id)?;
    let Some(job) = job else {
        return Ok(PresetStatus::Unsupported);
    };
    let result = if no_wait {
        if queued { None } else { job.get() }
    } else {
        Some(job.wait())
    };
    match result {
        None => Ok(PresetStatus::Pending),
        Some(Ok(index)) => Ok(PresetStatus::Complete(Arc::clone(index))),
        Some(Err(err)) => Err(ClapError::PresetIndex(io::Error::other(err.clone()))),
    }
}

impl Cache {
    fn request(&mut self, id: &str) -> Result<(Option<Arc<Job>>, bool), ClapError> {
        if let Some(job) = self.jobs.get(id) {
            return Ok((job.clone(), false));
        }
        let Some(bundle) = owner::preset_bundle(id)? else {
            self.jobs.insert(id.to_owned(), None);
            return Ok((None, false));
        };
        if self.send.is_none() {
            let (send, receive) = mpsc::channel::<Scan>();
            thread::Builder::new()
                .name("ff-clap-presets".into())
                .spawn(move || {
                    for Scan(id, bundle, job) in receive {
                        let _result = job.set(build_index(&id, &bundle).map(Arc::new));
                    }
                })
                .map_err(ClapError::PresetIndex)?;
            self.send = Some(send);
        }
        let job = Arc::new(Job::new());
        self.send
            .as_ref()
            .expect("preset worker was started")
            .send(Scan(id.to_owned(), bundle, Arc::clone(&job)))
            .map_err(|_disconnected| ClapError::PresetIndex(io::Error::other("worker stopped")))?;
        self.jobs.insert(id.to_owned(), Some(Arc::clone(&job)));
        Ok((Some(job), true))
    }
}

impl Entry {
    pub(super) fn preset_bundle(&self) -> Option<PathBuf> {
        self.0.get_factory::<PresetDiscoveryFactory<'_>>()?;
        Some(self.1.clone())
    }
}

fn build_index(id: &str, bundle: &Path) -> Result<PresetIndex, String> {
    let entry = discovery::load_installed(bundle).ok_or("could not reopen the plugin entry")?;
    let factory = entry
        .0
        .get_factory::<PresetDiscoveryFactory<'_>>()
        .ok_or("the reopened entry has no preset discovery factory")?;
    let host = crate::host_info();
    let mut rows = BTreeMap::new();
    let mut skipped = 0;
    for descriptor in factory.provider_descriptors() {
        let provider = descriptor
            .id()
            .and_then(|id| Provider::instantiate(Indexer::default(), &entry.0, id, &host).ok());
        let Some(mut provider) = provider else {
            skipped += 1;
            continue;
        };
        let Indexer {
            extensions,
            locations,
            soundpacks,
        } = std::mem::take(provider.indexer_mut());
        let (mut dirs, mut files) = (BTreeSet::new(), BTreeSet::new());
        for declared in locations {
            let mut visit = |location: Location<'_>, folder: &str| {
                let mut receiver = Receiver {
                    id,
                    ..Receiver::default()
                };
                provider.get_metadata(location, &mut receiver);
                skipped += receiver.skipped;
                let path = location.file_path();
                let location = path.map_or_else(|| "plugin".into(), text);
                for meta in receiver.presets {
                    if meta.has_plugin && !meta.matches_plugin {
                        continue;
                    }
                    let reference = meta
                        .key
                        .map_or_else(|| location.clone(), |key| format!("{location}#{key}"));
                    let flags = meta.flags.unwrap_or(declared.flags);
                    let preset = Preset {
                        name: meta.name.unwrap_or_else(|| {
                            path.and_then(|path| file_path(path).file_stem())
                                .map_or_else(
                                    || location.clone(),
                                    |stem| stem.to_string_lossy().into_owned(),
                                )
                        }),
                        reference: reference.clone(),
                        category: if folder.is_empty() {
                            meta.features.first().cloned().unwrap_or_default()
                        } else {
                            folder.into()
                        },
                        collection: meta
                            .soundpack
                            .and_then(|id| soundpacks.get(&id).cloned())
                            .unwrap_or_else(|| declared.name.clone()),
                        location: location.clone(),
                        features: meta.features,
                        factory: flags.contains(Flags::IS_FACTORY_CONTENT),
                        user: flags.contains(Flags::IS_USER_CONTENT),
                    };
                    rows.entry(reference).or_insert(preset);
                }
            };
            if let Some(root) = declared.path.as_deref() {
                let root = file_path(root);
                discovery::walk_files(root.to_owned(), &mut dirs, |path, canonical| {
                    if (root == path
                        || extensions.is_empty()
                        || extensions.iter().any(|extension| {
                            extension.is_empty()
                                || path
                                    .extension()
                                    .is_some_and(|suffix| suffix.as_bytes() == extension)
                        }))
                        && files.insert(canonical)
                        && let Ok(path_c) = CString::new(path.as_os_str().as_bytes())
                    {
                        let folder = path
                            .parent()
                            .and_then(|parent| parent.strip_prefix(root).ok())
                            .unwrap_or_else(|| Path::new(""));
                        visit(Location::File { path: &path_c }, &folder.to_string_lossy());
                    }
                });
            } else {
                visit(Location::Plugin, "");
            }
        }
    }
    let mut presets: Vec<_> = rows.into_values().collect();
    presets.sort_unstable_by(|a, b| {
        (&a.category, &a.name, &a.reference).cmp(&(&b.category, &b.name, &b.reference))
    });
    Ok(PresetIndex { presets, skipped })
}

fn file_path(path: &CStr) -> &Path {
    Path::new(OsStr::from_bytes(path.to_bytes()))
}

fn text(value: &CStr) -> String {
    value.to_string_lossy().into_owned()
}

#[derive(Default)]
struct Indexer {
    extensions: Vec<Vec<u8>>,
    locations: Vec<DeclaredLocation>,
    soundpacks: BTreeMap<CString, String>,
}

struct DeclaredLocation {
    name: String,
    path: Option<CString>,
    flags: Flags,
}

impl IndexerImpl for Indexer {
    fn declare_filetype(&mut self, file_type: FileType<'_>) -> Result<(), HostError> {
        self.extensions
            .push(file_type.file_extension.unwrap_or(c"").to_bytes().to_vec());
        Ok(())
    }

    fn declare_location(&mut self, location: LocationInfo<'_>) -> Result<(), HostError> {
        self.locations.push(DeclaredLocation {
            name: text(location.name),
            path: location.location.file_path().map(CStr::to_owned),
            flags: location.flags,
        });
        Ok(())
    }

    fn declare_soundpack(&mut self, soundpack: Soundpack<'_>) -> Result<(), HostError> {
        self.soundpacks
            .insert(soundpack.id.to_owned(), text(soundpack.name));
        Ok(())
    }
}

#[derive(Default)]
struct Receiver<'a> {
    id: &'a str,
    skipped: usize,
    presets: Vec<Metadata>,
}

#[derive(Default)]
struct Metadata {
    name: Option<String>,
    key: Option<String>,
    has_plugin: bool,
    matches_plugin: bool,
    soundpack: Option<CString>,
    flags: Option<Flags>,
    features: Vec<String>,
}

impl MetadataReceiverImpl for Receiver<'_> {
    fn on_error(&mut self, _error_code: i32, _error_message: Option<&CStr>) {
        self.skipped += 1;
    }

    fn begin_preset(&mut self, name: Option<&CStr>, key: Option<&CStr>) -> Result<(), HostError> {
        self.presets.push(Metadata {
            name: name.map(text),
            key: key.map(text),
            ..Metadata::default()
        });
        Ok(())
    }

    fn add_plugin_id(&mut self, plugin: UniversalPluginId<'_>) {
        if let Some(preset) = self.presets.last_mut() {
            preset.has_plugin = true;
            preset.matches_plugin |=
                plugin.abi == c"clap" && plugin.id.to_bytes() == self.id.as_bytes();
        }
    }

    fn set_soundpack_id(&mut self, id: &CStr) {
        if let Some(preset) = self.presets.last_mut() {
            preset.soundpack = Some(id.to_owned());
        }
    }

    fn set_flags(&mut self, flags: Flags) {
        if let Some(preset) = self.presets.last_mut() {
            preset.flags = Some(flags);
        }
    }

    fn add_feature(&mut self, feature: &CStr) {
        if let Some(preset) = self.presets.last_mut() {
            preset.features.push(text(feature));
        }
    }

    fn add_creator(&mut self, _creator: &CStr) {}
    fn set_description(&mut self, _description: &CStr) {}
    fn set_timestamps(&mut self, _creation: Option<Timestamp>, _modified: Option<Timestamp>) {}
    fn add_extra_info(&mut self, _key: &CStr, _value: &CStr) {}
}
