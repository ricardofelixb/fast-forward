use std::{borrow::Cow, sync::LazyLock};

use crate::{
    CommandError, Kit, Patch, Pitch, Project, Ticks,
    model::factory_kits,
    patch::{check_name, choices, invalid},
};

pub(crate) const FACTORY_PREFIX: &str = "factory:";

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
    /// A kit mapping receive notes to patch graphs.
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
    /// A validated pad map.
    Kit(&'a Kit),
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
            CatalogPayload::Kit(_) => CatalogKind::Kit,
        }
    }

    /// Returns the graph if the entry is a patch.
    pub fn patch(self) -> Option<&'a Patch> {
        match self.payload {
            CatalogPayload::Patch(patch) => Some(patch),
            CatalogPayload::Kit(_) => None,
        }
    }
}

pub(crate) const INIT: CatalogId<'static> = CatalogId {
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

fn factory_entries(kits: &[Kit]) -> impl DoubleEndedIterator<Item = CatalogEntry<'_>> {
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
        .chain(
            kits.iter()
                .map(|kit| kit_entry(CatalogOrigin::Factory, kit)),
        )
}

fn kit_entry(origin: CatalogOrigin, kit: &Kit) -> CatalogEntry<'_> {
    CatalogEntry {
        id: CatalogId {
            origin,
            name: kit.name(),
        },
        category: (origin == CatalogOrigin::Factory).then_some("kit"),
        tags: &[],
        preview: PreviewPolicy::Melodic,
        payload: CatalogPayload::Kit(kit),
    }
}

fn find_entry<'a>(
    mut entries: impl Iterator<Item = CatalogEntry<'a>>,
    id: CatalogId<'_>,
) -> Option<CatalogEntry<'a>> {
    entries.find(|entry| entry.id == id)
}

fn init_from(entries: impl Iterator<Item = CatalogEntry<'static>>) -> &'static Patch {
    find_entry(entries, INIT)
        .and_then(CatalogEntry::patch)
        .expect("the factory catalog defines the init patch")
}

/// The embedded read-only default patch.
///
/// # Panics
/// Panics if the compiled-in catalog is missing the default patch.
pub fn init_patch() -> &'static Patch {
    init_from(factory_entries(factory_kits()))
}

// Factory pads use the same parser and exact-origin lookup, including while
// the embedded catalog is being initialized from a not-yet-published kit slice.
pub(crate) fn resolve_factory<'a>(kits: &'a [Kit], reference: &str) -> Option<CatalogEntry<'a>> {
    let (_, name) = parse_reference(reference)?;
    find_entry(
        factory_entries(kits),
        CatalogId {
            origin: CatalogOrigin::Factory,
            name,
        },
    )
}

fn parse_reference(reference: &str) -> Option<(bool, &str)> {
    let qualified = reference.strip_prefix(FACTORY_PREFIX);
    let name = qualified.unwrap_or(reference);
    check_name("sound name", name).ok()?;
    Some((qualified.is_some(), name))
}

impl Project {
    fn project_entries(&self) -> impl Iterator<Item = CatalogEntry<'_>> {
        self.patches()
            .iter()
            .map(|patch| CatalogEntry {
                id: CatalogId {
                    origin: CatalogOrigin::Project,
                    name: patch.name(),
                },
                category: None,
                tags: &[],
                preview: PreviewPolicy::Melodic,
                payload: CatalogPayload::Patch(patch.as_ref()),
            })
            .chain(
                self.kits()
                    .iter()
                    .map(|kit| kit_entry(CatalogOrigin::Project, kit)),
            )
    }

    /// Browses factory sounds first, then project patches and kits in creation order per kind.
    pub fn catalog(&self) -> impl Iterator<Item = CatalogEntry<'_>> {
        factory_entries(factory_kits()).chain(self.project_entries())
    }

    /// Looks up a sound by its exact origin and name.
    pub fn catalog_entry(&self, id: CatalogId<'_>) -> Option<CatalogEntry<'_>> {
        match id.origin {
            CatalogOrigin::Factory => find_entry(factory_entries(factory_kits()), id),
            CatalogOrigin::Project => find_entry(self.project_entries(), id),
        }
    }

    /// Resolves a bare name project-first, or `factory:<name>` in the factory only.
    ///
    /// # Errors
    /// Returns an error if the reference is invalid or no sound matches it.
    pub fn resolve_sound(&self, reference: &str) -> Result<CatalogEntry<'_>, CommandError> {
        self.find_sound(reference)
            .ok_or_else(|| self.unknown_sound(reference, "sound"))
    }

    pub(crate) fn find_sound(&self, reference: &str) -> Option<CatalogEntry<'_>> {
        let (factory_only, name) = parse_reference(reference)?;
        if !factory_only
            && let Some(entry) = self.catalog_entry(CatalogId {
                origin: CatalogOrigin::Project,
                name,
            })
        {
            return Some(entry);
        }
        self.catalog_entry(CatalogId {
            origin: CatalogOrigin::Factory,
            name,
        })
    }

    /// Returns the shortest reference that selects this catalog identity in the project.
    pub fn sound_reference<'a>(&self, id: CatalogId<'a>) -> Cow<'a, str> {
        if id.origin == CatalogOrigin::Factory
            && self
                .catalog_entry(CatalogId {
                    origin: CatalogOrigin::Project,
                    name: id.name,
                })
                .is_some()
        {
            format!("{FACTORY_PREFIX}{}", id.name).into()
        } else {
            id.name.into()
        }
    }

    pub(crate) fn unknown_sound(&self, reference: &str, kind: &str) -> CommandError {
        let names: Vec<_> = self
            .catalog()
            .filter(|entry| match kind {
                "patch" => entry.kind() == CatalogKind::Patch,
                "kit" => entry.kind() == CatalogKind::Kit,
                _ => true,
            })
            .map(|entry| self.sound_reference(entry.id))
            .collect();
        invalid(format!(
            "unknown {kind} {reference:?}. {}: {}",
            if kind == "patch" { "Patches" } else { "Sounds" },
            choices(names.iter().map(AsRef::as_ref))
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::ptr;

    use super::{INIT, factory_entries, init_from, init_patch};

    #[test]
    fn init_resolution_does_not_depend_on_table_order() {
        let mut shuffled = factory_entries(&[]).rev().peekable();
        assert_ne!(shuffled.peek().unwrap().id, INIT);
        assert!(ptr::eq(init_from(shuffled), init_patch()));
    }
}
