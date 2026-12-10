use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::CStr,
    path::{Path, PathBuf},
    rc::Rc,
};

use clack_host::plugin::features::{AUDIO_EFFECT, INSTRUMENT};

use crate::Entry;

#[cfg(feature = "test-synth")]
pub(crate) mod fixture;

/// Metadata advertised by a CLAP plugin factory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Descriptor {
    /// Stable plugin ID, not a filename.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Vendor name, or an empty string when omitted.
    pub vendor: String,
    /// Features advertised by the plugin, such as `instrument`.
    pub features: Vec<String>,
}

impl Descriptor {
    pub(super) fn is_instrument(&self) -> bool {
        self.has_feature(INSTRUMENT)
    }

    /// Whether the descriptor declares the CLAP `audio-effect` feature.
    #[must_use]
    pub fn is_effect(&self) -> bool {
        self.has_feature(AUDIO_EFFECT)
    }

    /// Declared plugin kinds, with instrument before effect when both apply.
    #[must_use]
    pub fn kinds(&self) -> Vec<&'static str> {
        [
            self.is_instrument().then_some("instrument"),
            self.is_effect().then_some("effect"),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    fn has_feature(&self, expected: &CStr) -> bool {
        self.features
            .iter()
            .any(|feature| feature.as_bytes() == expected.to_bytes())
    }
}

/// First descriptor and owning entry for each ID on this CLAP owner.
#[derive(Debug)]
pub struct Catalog<E = Entry>(BTreeMap<String, (Descriptor, Rc<E>)>);

impl Catalog {
    /// Discovers native entries on the calling CLAP owner, using Linux CLAP roots.
    /// Keep this catalog on that owner for the process lifetime to avoid reloading.
    /// Search roots must be trusted: loading them executes native code.
    pub(super) fn installed() -> Self {
        let env_paths = env::var_os("CLAP_PATH").unwrap_or_default();
        let home = env::home_dir().map(|home| home.join(".clap"));
        let roots = env::split_paths(&env_paths)
            .filter(|path| !path.as_os_str().is_empty())
            .chain(home);
        // CLI tests must not load native code from the machine's installation.
        let system = PathBuf::from("/usr/lib/clap");
        #[cfg(feature = "test-synth")]
        let system = env::var_os(fixture::SYSTEM_ROOT).map_or(system, PathBuf::from);
        Self::from_entries(roots.chain([system]))
    }

    fn from_entries(roots: impl IntoIterator<Item = PathBuf>) -> Self {
        Self::discover(roots, |path| {
            let entry = load_installed(path)?;
            let descriptors = entry.descriptors();
            Some((entry, descriptors))
        })
    }
}

// Reopen only paths that came from the installed catalog.
pub(super) fn load_installed(path: &Path) -> Option<Entry> {
    #[cfg(feature = "test-synth")]
    if env::var_os(fixture::SYSTEM_ROOT).is_some() {
        return fixture::load(path);
    }
    Entry::load_trusted(path).ok()
}

impl<E> Catalog<E> {
    // Visit files in lexical order without following a directory more than once.
    pub(super) fn walk_files(
        roots: impl IntoIterator<Item = impl AsRef<Path>>,
        visited_dirs: &mut BTreeSet<PathBuf>,
        skip_hidden: bool,
        mut visit: impl FnMut(&Path, &Path, PathBuf),
    ) {
        for root in roots {
            let Ok(root) = std::path::absolute(root) else {
                continue;
            };
            let mut pending = vec![root.clone()];
            while let Some(path) = pending.pop() {
                let Ok(canonical) = path.canonicalize() else {
                    continue;
                };
                let Ok(metadata) = canonical.metadata() else {
                    continue;
                };
                if metadata.is_dir() {
                    if visited_dirs.insert(canonical)
                        && let Ok(children) = path.read_dir()
                    {
                        let mut paths: Vec<_> = children
                            .flatten()
                            .filter(|entry| {
                                !skip_hidden
                                    || !entry.file_name().as_encoded_bytes().starts_with(b".")
                            })
                            .map(|entry| entry.path())
                            .collect();
                        paths.sort_unstable();
                        pending.extend(paths.into_iter().rev());
                    }
                } else if metadata.is_file() {
                    visit(&root, &path, canonical);
                }
            }
        }
    }

    /// Scans roots in order and visits children in filename order.
    /// The source receives the discovered path, never the canonical target.
    pub fn discover(
        roots: impl IntoIterator<Item = impl AsRef<Path>>,
        mut load: impl FnMut(&Path) -> Option<(E, Vec<Descriptor>)>,
    ) -> Self {
        let (mut visited_dirs, mut visited_libraries) = (BTreeSet::new(), BTreeSet::new());
        let mut by_id = BTreeMap::new();
        Self::walk_files(roots, &mut visited_dirs, false, |_, path, canonical| {
            let is_bundle = path
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().ends_with(b".clap"));
            if is_bundle
                && visited_libraries.insert(canonical)
                && let Some((entry, descriptors)) = load(path)
            {
                let entry = Rc::new(entry);
                for descriptor in descriptors {
                    by_id
                        .entry(descriptor.id.clone())
                        .or_insert_with(|| (descriptor, Rc::clone(&entry)));
                }
            }
        });
        Self(by_id)
    }

    fn descriptors(&self) -> impl Iterator<Item = &Descriptor> {
        self.0.values().map(|(descriptor, _)| descriptor)
    }

    pub(super) fn plugins(&self) -> impl Iterator<Item = &Descriptor> {
        self.descriptors()
            .filter(|descriptor| descriptor.is_instrument() || descriptor.is_effect())
    }

    /// Lists instrument descriptors in ID order.
    pub fn instruments(&self) -> impl Iterator<Item = &Descriptor> {
        self.descriptors()
            .filter(|descriptor| descriptor.is_instrument())
    }

    /// Lists effect descriptors in ID order.
    pub fn effects(&self) -> impl Iterator<Item = &Descriptor> {
        self.descriptors()
            .filter(|descriptor| descriptor.is_effect())
    }

    /// Looks up the winning entry if the descriptor is an instrument.
    #[must_use]
    pub fn instrument(&self, id: &str) -> Option<&E> {
        let (descriptor, entry) = self.0.get(id)?;
        descriptor.is_instrument().then_some(entry.as_ref())
    }

    /// Looks up the winning entry if the descriptor is an effect.
    #[must_use]
    pub fn effect(&self, id: &str) -> Option<&E> {
        let (descriptor, entry) = self.0.get(id)?;
        descriptor.is_effect().then_some(entry.as_ref())
    }

    /// Looks up the winning entry by descriptor ID, regardless of plugin kind.
    pub fn entry(&self, id: &str) -> Option<&E> {
        self.0.get(id).map(|(_, entry)| entry.as_ref())
    }
}
