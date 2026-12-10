use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    path::{Path, PathBuf},
    rc::Rc,
};

use clack_host::plugin::features::INSTRUMENT;

use crate::Entry;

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

/// First descriptor and owning entry for each ID on this CLAP owner.
#[derive(Debug)]
pub struct Catalog<E = Entry>(BTreeMap<String, (Descriptor, Rc<E>)>);

impl Catalog {
    /// Discovers native entries on the calling CLAP owner, using Linux CLAP roots.
    /// Keep this catalog on that owner for the process lifetime to avoid reloading.
    /// Search roots must be trusted: loading them executes native code.
    pub fn installed() -> Self {
        let env_paths = env::var_os("CLAP_PATH").unwrap_or_default();
        let home = env::home_dir().map(|home| home.join(".clap"));
        let roots = env::split_paths(&env_paths)
            .filter(|path| !path.as_os_str().is_empty())
            .chain(home)
            .chain([PathBuf::from("/usr/lib/clap")]);
        Self::discover(roots, |path| {
            let entry = Entry::load_trusted(path).ok()?;
            let descriptors = entry.descriptors();
            Some((entry, descriptors))
        })
    }
}

impl<E> Catalog<E> {
    /// Scans roots in order and visits children in filename order.
    /// The source receives the discovered path, never the canonical target.
    pub fn discover(
        roots: impl IntoIterator<Item = impl AsRef<Path>>,
        mut load: impl FnMut(&Path) -> Option<(E, Vec<Descriptor>)>,
    ) -> Self {
        let (mut visited_dirs, mut visited_libraries) = (BTreeSet::new(), BTreeSet::new());
        let mut by_id = BTreeMap::new();
        for root in roots {
            let Ok(root) = std::path::absolute(root) else {
                continue;
            };
            let mut pending = vec![root];
            while let Some(path) = pending.pop() {
                let is_bundle = path
                    .file_name()
                    .is_some_and(|name| name.as_encoded_bytes().ends_with(b".clap"));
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
                        let mut paths: Vec<_> =
                            children.flatten().map(|entry| entry.path()).collect();
                        paths.sort_unstable();
                        pending.extend(paths.into_iter().rev());
                    }
                } else if is_bundle
                    && metadata.is_file()
                    && visited_libraries.insert(canonical)
                    && let Some((entry, descriptors)) = load(&path)
                {
                    let entry = Rc::new(entry);
                    for descriptor in descriptors {
                        by_id
                            .entry(descriptor.id.clone())
                            .or_insert_with(|| (descriptor, Rc::clone(&entry)));
                    }
                }
            }
        }
        Self(by_id)
    }

    /// Lists instrument descriptors in ID order.
    pub fn instruments(&self) -> impl Iterator<Item = &Descriptor> {
        self.0
            .values()
            .map(|(descriptor, _)| descriptor)
            .filter(|descriptor| {
                descriptor
                    .features
                    .iter()
                    .any(|feature| feature.as_bytes() == INSTRUMENT.to_bytes())
            })
    }

    /// Looks up the winning entry by descriptor ID, regardless of plugin kind.
    pub fn entry(&self, id: &str) -> Option<&E> {
        self.0.get(id).map(|(_, entry)| entry.as_ref())
    }
}
