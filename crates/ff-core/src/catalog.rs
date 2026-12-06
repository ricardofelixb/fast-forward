use std::sync::LazyLock;

use crate::{Patch, Pitch, Project, Ticks};

/// The namespace a sound belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CatalogOrigin {
    /// An embedded, read-only sound.
    Factory,
    /// A user sound stored in the project.
    Project,
}

impl CatalogOrigin {
    /// The origin label used when browsing sounds.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Factory => "factory",
            Self::Project => "project",
        }
    }
}

/// A sound's identity, independent of its kind or position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CatalogId<'a> {
    /// The namespace containing the name.
    pub origin: CatalogOrigin,
    /// The name within that namespace.
    pub name: &'a str,
}

/// The type of sound an entry plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogKind {
    /// A pitched or percussive patch graph.
    Patch,
    /// Reserved for playable kits.
    Kit,
}

/// How an entry should be previewed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PreviewPolicy {
    /// Use a melodic pitch from context, or fall back to the default note.
    Melodic,
}

/// The fallback note for an audition without explicit note parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewNote {
    /// MIDI pitch.
    pub pitch: Pitch,
    /// MIDI velocity.
    pub velocity: u8,
    /// How long to hold the note before release.
    pub length: Ticks,
}

impl PreviewPolicy {
    /// Returns the default note in the absence of an override or track context.
    pub fn default_note(self) -> PreviewNote {
        match self {
            Self::Melodic => PreviewNote {
                pitch: Pitch::MIDDLE_C,
                velocity: 100,
                length: Ticks::BEAT,
            },
        }
    }
}

/// Playable data associated with a catalog entry.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum CatalogPayload<'a> {
    /// A validated patch graph.
    Patch(&'a Patch),
}

/// A borrowed sound and its browsing metadata.
#[derive(Clone, Copy, Debug)]
pub struct CatalogEntry<'a> {
    /// Stable identity within the catalog.
    pub id: CatalogId<'a>,
    /// Factory category, absent for project patches.
    pub category: Option<&'static str>,
    /// Descriptive keywords for the sound.
    pub tags: &'static [&'static str],
    /// Audition policy.
    pub preview: PreviewPolicy,
    /// The playable sound.
    pub payload: CatalogPayload<'a>,
}

impl<'a> CatalogEntry<'a> {
    /// Returns the sound kind.
    pub fn kind(self) -> CatalogKind {
        match self.payload {
            CatalogPayload::Patch(_) => CatalogKind::Patch,
        }
    }

    /// Returns the graph if the entry is a patch.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "no kit payloads are published yet"
    )]
    pub fn patch(self) -> Option<&'a Patch> {
        match self.payload {
            CatalogPayload::Patch(patch) => Some(patch),
        }
    }
}

const INIT: CatalogId<'static> = CatalogId {
    origin: CatalogOrigin::Factory,
    name: "init",
};

pub(crate) const INIT_NAME: &str = INIT.name;

struct FactoryPatch {
    id: CatalogId<'static>,
    category: &'static str,
    tags: &'static [&'static str],
    preview: PreviewPolicy,
    graph: &'static str,
}

const fn patch(
    name: &'static str,
    category: &'static str,
    tags: &'static [&'static str],
    graph: &'static str,
) -> FactoryPatch {
    FactoryPatch {
        id: CatalogId {
            origin: CatalogOrigin::Factory,
            name,
        },
        category,
        tags,
        preview: PreviewPolicy::Melodic,
        graph,
    }
}

const FACTORY: &[FactoryPatch] = &[
    patch(
        INIT_NAME,
        "basic",
        &["saw"],
        include_str!("../../../patches/init.json"),
    ),
    patch(
        "warm-pad",
        "pad",
        &["triangle", "reverb"],
        include_str!("../../../patches/warm-pad.json"),
    ),
    patch(
        "sub-bass",
        "bass",
        &["sine", "sub"],
        include_str!("../../../patches/sub-bass.json"),
    ),
    patch(
        "pluck",
        "pluck",
        &["triangle", "short"],
        include_str!("../../../patches/pluck.json"),
    ),
    patch(
        "lead",
        "lead",
        &["square", "drive"],
        include_str!("../../../patches/lead.json"),
    ),
    patch(
        "keys",
        "keys",
        &["sine", "triangle", "delay"],
        include_str!("../../../patches/keys.json"),
    ),
];

/// The embedded read-only patch graphs in catalog order.
pub fn factory_patches() -> &'static [Patch] {
    static PATCHES: LazyLock<Box<[Patch]>> = LazyLock::new(|| {
        FACTORY
            .iter()
            .map(|entry| {
                serde_json::from_str(entry.graph).expect("the embedded factory patch is valid")
            })
            .collect()
    });
    &PATCHES
}

fn factory_entries<'a>() -> impl DoubleEndedIterator<Item = CatalogEntry<'a>> {
    FACTORY
        .iter()
        .zip(factory_patches())
        .map(|(entry, graph)| CatalogEntry {
            id: entry.id,
            category: Some(entry.category),
            tags: entry.tags,
            preview: entry.preview,
            payload: CatalogPayload::Patch(graph),
        })
}

fn find_entry<'a>(
    mut entries: impl Iterator<Item = CatalogEntry<'a>>,
    id: CatalogId<'_>,
) -> Option<CatalogEntry<'a>> {
    entries.find(|entry| entry.id == id)
}

fn patch_from<'a>(
    entries: impl Iterator<Item = CatalogEntry<'a>>,
    id: CatalogId<'_>,
) -> Option<&'a Patch> {
    find_entry(entries, id)?.patch()
}

/// The embedded read-only default patch.
///
/// # Panics
/// Panics if the compiled-in catalog is missing the default patch.
pub fn init_patch() -> &'static Patch {
    patch_from(factory_entries(), INIT).expect("the factory catalog defines the init patch")
}

pub(crate) fn factory_patch(name: &str) -> Option<&'static Patch> {
    patch_from(
        factory_entries(),
        CatalogId {
            origin: CatalogOrigin::Factory,
            name,
        },
    )
}

impl Project {
    fn project_entries(&self) -> impl Iterator<Item = CatalogEntry<'_>> {
        self.patches().iter().map(|patch| CatalogEntry {
            id: CatalogId {
                origin: CatalogOrigin::Project,
                name: patch.name(),
            },
            category: None,
            tags: &[],
            preview: PreviewPolicy::Melodic,
            payload: CatalogPayload::Patch(patch.as_ref()),
        })
    }

    /// Browses factory sounds first, then project sounds in creation order.
    pub fn catalog(&self) -> impl Iterator<Item = CatalogEntry<'_>> {
        factory_entries().chain(self.project_entries())
    }

    /// Looks up a sound by its exact origin and name.
    pub fn catalog_entry(&self, id: CatalogId<'_>) -> Option<CatalogEntry<'_>> {
        match id.origin {
            CatalogOrigin::Factory => find_entry(factory_entries(), id),
            CatalogOrigin::Project => find_entry(self.project_entries(), id),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ptr;

    use super::{INIT, factory_entries, init_patch, patch_from};

    #[test]
    fn init_resolution_does_not_depend_on_table_order() {
        let mut shuffled = factory_entries().rev().peekable();
        assert_ne!(shuffled.peek().unwrap().id, INIT);
        assert!(ptr::eq(patch_from(shuffled, INIT).unwrap(), init_patch()));
    }
}
