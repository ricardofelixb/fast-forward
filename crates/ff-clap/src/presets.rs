use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{CStr, CString, OsStr},
    io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError, mpsc},
    thread,
};

use clack_extensions::preset_discovery::prelude::*;
use clack_host::prelude::HostError;

use crate::{Catalog, ClapError, Entry, Instance, discovery, owner};

/// Where a CLAP preset is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetLocation {
    /// A filesystem location provided by the plugin.
    File(PathBuf),
    /// A preset stored by the plugin itself.
    Plugin,
}

/// Display metadata for one discovered preset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preset {
    /// Display name.
    pub name: String,
    /// Unique reference within this plugin.
    pub reference: String,
    /// Relative folder or first feature.
    pub category: String,
    /// Soundpack or declared location name.
    pub collection: String,
    /// File or built-in location as supplied by the provider.
    pub location: PresetLocation,
    /// Provider key for a preset within the location, if any.
    pub load_key: Option<CString>,
    /// Features declared by the provider.
    pub features: Vec<String>,
    /// Whether this is factory content.
    pub factory: bool,
    /// Whether this is user content.
    pub user: bool,
}

impl PresetLocation {
    /// The file path or `plugin`, for display.
    pub fn label(&self) -> std::borrow::Cow<'_, str> {
        match self {
            Self::File(path) => path.to_string_lossy(),
            Self::Plugin => "plugin".into(),
        }
    }
}

impl Instance {
    pub(crate) fn preset_loader(&mut self) -> Result<PluginPresetLoad, ClapError> {
        self.0
            .plugin_handle()
            .get_extension::<PluginPresetLoad>()
            .ok_or(ClapError::NoPresetLoad)
    }

    pub(crate) fn load_preset(
        &mut self,
        location: &PresetLocation,
        load_key: Option<&CStr>,
    ) -> Result<(), ClapError> {
        let path = match location {
            PresetLocation::File(path) => Some(
                CString::new(path.as_os_str().as_bytes())
                    .map_err(|error| ClapError::PresetLoadFailed(error.to_string()))?,
            ),
            PresetLocation::Plugin => None,
        };
        self.0.access_handler(|host| host.preset.error.set(None));
        let load = self.preset_loader()?;
        let plugin = self.0.plugin_handle();
        let location = path
            .as_deref()
            .map_or(Location::Plugin, |path| Location::File { path });
        load.load_from_location(&plugin, location, load_key)
            .map_err(|error| {
                ClapError::PresetLoadFailed(
                    self.0
                        .access_handler(|host| host.preset.error.take())
                        .unwrap_or_else(|| error.to_string()),
                )
            })?;
        // A successful return is enough; the loaded callback may arrive later or not at all.
        self.dispatch_callback();
        Ok(())
    }
}

/// A finished scan of a plugin's providers.
#[derive(Debug, PartialEq, Eq)]
pub struct PresetIndex {
    /// Presets sorted by category, name and reference.
    pub presets: Vec<Preset>,
    /// Failed providers and errors reported through the metadata receiver.
    pub skipped: usize,
}

/// Status of a plugin's process-wide preset index.
#[derive(Debug)]
pub enum PresetStatus {
    /// The entry has no preset discovery factory.
    Unsupported,
    /// The scan is queued or in progress.
    Pending,
    /// The scan finished, possibly with no presets.
    Complete(Arc<PresetIndex>),
}

type Job = OnceLock<Result<Arc<PresetIndex>, &'static str>>;
static JOBS: Mutex<BTreeMap<String, Option<Arc<Job>>>> = Mutex::new(BTreeMap::new());
struct Scan(String, PathBuf, Arc<Job>);
static WORKER: LazyLock<io::Result<mpsc::Sender<Scan>>> = LazyLock::new(|| {
    let (send, receive) = mpsc::channel();
    thread::Builder::new()
        .name("ff-clap-presets".into())
        .spawn(move || {
            for Scan(id, bundle, job) in receive {
                let _set = job.set(build_index(&id, &bundle).map(Arc::new));
            }
        })?;
    Ok(send)
});

/// Starts or reads the preset index on the control thread. With `no_wait`, a newly queued
/// scan reports [`PresetStatus::Pending`], even if it finishes before the next poll.
///
/// # Errors
/// Returns an error if the plugin cannot be resolved or the worker cannot scan its entry.
pub fn preset_index(id: &str, no_wait: bool) -> Result<PresetStatus, ClapError> {
    let mut jobs = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
    let (job, queued) = if let Some(job) = jobs.get(id) {
        (job.clone(), false)
    } else {
        let job = owner::preset_bundle(id)?
            .map(|bundle| start_scan(id, bundle))
            .transpose()?;
        jobs.insert(id.into(), job.clone());
        (job, true)
    };
    drop(jobs);
    let Some(job) = job else {
        return Ok(PresetStatus::Unsupported);
    };
    if no_wait && queued {
        return Ok(PresetStatus::Pending);
    }
    match if no_wait { job.get() } else { Some(job.wait()) } {
        None => Ok(PresetStatus::Pending),
        Some(Ok(index)) => Ok(PresetStatus::Complete(Arc::clone(index))),
        Some(Err(err)) => Err(worker_error(*err)),
    }
}

/// Drops the cached index so the next lookup starts a fresh scan.
pub fn invalidate_preset_index(id: &str) {
    JOBS.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(id);
}

fn start_scan(id: &str, bundle: PathBuf) -> Result<Arc<Job>, ClapError> {
    let job = Arc::new(Job::new());
    WORKER
        .as_ref()
        .map_err(|err| worker_error(err.to_string()))?
        .send(Scan(id.into(), bundle, Arc::clone(&job)))
        .map_err(|_disconnected| worker_error("worker stopped"))?;
    Ok(job)
}

fn worker_error(message: impl Into<String>) -> ClapError {
    ClapError::PresetIndex(io::Error::other(message.into()))
}

impl Entry {
    pub(super) fn preset_bundle(&self) -> Option<PathBuf> {
        self.0.get_factory::<PresetDiscoveryFactory<'_>>()?;
        Some(self.1.clone())
    }
}

fn build_index(id: &str, bundle: &Path) -> Result<PresetIndex, &'static str> {
    let entry = discovery::load_installed(bundle).ok_or("could not reopen the plugin entry")?;
    let factory = entry
        .0
        .get_factory::<PresetDiscoveryFactory<'_>>()
        .ok_or("the reopened entry has no preset discovery factory")?;
    let host = crate::host_info();
    let mut rows = BTreeMap::new();
    let mut skipped = 0;
    for descriptor in factory.provider_descriptors() {
        let Some(mut provider) = descriptor
            .id()
            .and_then(|id| Provider::instantiate(Indexer::default(), &entry.0, id, &host).ok())
        else {
            skipped += 1;
            continue;
        };
        let indexer = std::mem::take(provider.indexer_mut());
        indexer.visit(|declared, folder, file| {
            let source = file.map_or(PresetLocation::Plugin, |path| {
                PresetLocation::File(path.to_owned())
            });
            let path = source.label().into_owned();
            let mut receiver = Receiver {
                id,
                soundpacks: &indexer.soundpacks,
                presets: Vec::new(),
                skipped: 0,
                base: Preset {
                    name: file
                        .and_then(Path::file_stem)
                        .map_or_else(|| path.clone(), |stem| stem.to_string_lossy().into_owned()),
                    reference: path,
                    location: source,
                    load_key: None,
                    category: folder.into(),
                    collection: declared.name.clone(),
                    features: Vec::new(),
                    factory: declared.flags.contains(Flags::IS_FACTORY_CONTENT),
                    user: declared.flags.contains(Flags::IS_USER_CONTENT),
                },
            };
            let path_c = file.map(|file| {
                CString::new(file.as_os_str().as_encoded_bytes())
                    .expect("paths come from a C string and filesystem entries")
            });
            let location = path_c
                .as_deref()
                .map_or(Location::Plugin, |path| Location::File { path });
            provider.get_metadata(location, &mut receiver);
            skipped += receiver.skipped;
            for (preset, matches) in receiver.presets {
                if matches != Some(false) {
                    rows.entry(preset.reference.clone()).or_insert(preset);
                }
            }
        });
    }
    let mut presets: Vec<_> = rows.into_values().collect();
    presets.sort_unstable_by(|a, b| {
        (&a.category, &a.name, &a.reference).cmp(&(&b.category, &b.name, &b.reference))
    });
    Ok(PresetIndex { presets, skipped })
}

#[derive(Default)]
struct Indexer {
    extensions: Vec<CString>,
    locations: Vec<DeclaredLocation>,
    soundpacks: BTreeMap<CString, String>,
}

struct DeclaredLocation {
    name: String,
    path: Option<PathBuf>,
    flags: Flags,
}

impl Indexer {
    fn visit(&self, mut visit: impl FnMut(&DeclaredLocation, &str, Option<&Path>)) {
        let (mut dirs, mut files) = (BTreeSet::new(), BTreeSet::new());
        for declared in &self.locations {
            let Some(root) = declared.path.as_deref() else {
                visit(declared, "", None);
                continue;
            };
            Catalog::<Entry>::walk_files([root], &mut dirs, |root, path, canonical| {
                if (root == path || self.matches_file(path)) && files.insert(canonical) {
                    let folder = path.parent().and_then(|dir| dir.strip_prefix(root).ok());
                    visit(
                        declared,
                        &folder.map_or_default(Path::to_string_lossy),
                        Some(path),
                    );
                }
            });
        }
    }

    fn matches_file(&self, path: &Path) -> bool {
        self.extensions.is_empty()
            || self.extensions.iter().any(|ext| {
                ext.is_empty()
                    || path
                        .extension()
                        .is_some_and(|suffix| suffix.as_encoded_bytes() == ext.to_bytes())
            })
    }
}

impl IndexerImpl for Indexer {
    fn declare_filetype(&mut self, file_type: FileType<'_>) -> Result<(), HostError> {
        self.extensions
            .push(file_type.file_extension.unwrap_or(c"").to_owned());
        Ok(())
    }

    fn declare_location(&mut self, location: LocationInfo<'_>) -> Result<(), HostError> {
        self.locations.push(DeclaredLocation {
            name: text(location.name),
            path: location
                .location
                .file_path()
                .map(|path| PathBuf::from(OsStr::from_bytes(path.to_bytes()))),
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

struct Receiver<'a> {
    id: &'a str,
    base: Preset,
    soundpacks: &'a BTreeMap<CString, String>,
    // No plugin IDs is distinct from plugin IDs that did not match.
    presets: Vec<(Preset, Option<bool>)>,
    skipped: usize,
}

impl MetadataReceiverImpl for Receiver<'_> {
    fn on_error(&mut self, _error_code: i32, _error_message: Option<&CStr>) {
        self.skipped += 1;
    }

    fn begin_preset(&mut self, name: Option<&CStr>, key: Option<&CStr>) -> Result<(), HostError> {
        let mut preset = self.base.clone();
        if let Some(name) = name {
            preset.name = text(name);
        }
        if let Some(key) = key {
            preset.reference.push('#');
            preset.reference.push_str(&key.to_string_lossy());
            preset.load_key = Some(key.to_owned());
        }
        self.presets.push((preset, None));
        Ok(())
    }

    fn add_plugin_id(&mut self, plugin: UniversalPluginId<'_>) {
        if let Some((_, matches)) = self.presets.last_mut() {
            *matches = Some(
                matches.unwrap_or(false)
                    || (plugin.abi == c"clap" && plugin.id.to_bytes() == self.id.as_bytes()),
            );
        }
    }

    fn set_soundpack_id(&mut self, id: &CStr) {
        if let Some((preset, _)) = self.presets.last_mut()
            && let Some(collection) = self.soundpacks.get(id)
        {
            preset.collection.clone_from(collection);
        }
    }

    fn set_flags(&mut self, flags: Flags) {
        if let Some((preset, _)) = self.presets.last_mut() {
            preset.factory = flags.contains(Flags::IS_FACTORY_CONTENT);
            preset.user = flags.contains(Flags::IS_USER_CONTENT);
        }
    }

    fn add_feature(&mut self, feature: &CStr) {
        if let Some((preset, _)) = self.presets.last_mut() {
            let feature = text(feature);
            if preset.category.is_empty() && preset.features.is_empty() {
                preset.category.clone_from(&feature);
            }
            preset.features.push(feature);
        }
    }

    fn add_creator(&mut self, _creator: &CStr) {}
    fn set_description(&mut self, _description: &CStr) {}
    fn set_timestamps(&mut self, _creation: Option<Timestamp>, _modified: Option<Timestamp>) {}
    fn add_extra_info(&mut self, _key: &CStr, _value: &CStr) {}
}

fn text(value: &CStr) -> String {
    value.to_string_lossy().into_owned()
}
