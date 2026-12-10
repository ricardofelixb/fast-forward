use std::{borrow::Cow, sync::LazyLock};

use serde::{Deserialize, Serialize};

use crate::{
    Command, CommandError, Kit, Patch, Pitch, Project, Ticks,
    model::factory_kits,
    patch::{check_name, choices, invalid},
};

mod kit_preview;

pub use kit_preview::{KitHit, KitPreview};

pub(crate) const FACTORY_PREFIX: &str = "factory:";
/// Prefix for references into the user's sound library.
pub const LIBRARY_PREFIX: &str = "library:";

/// The namespace a sound belongs to.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogOrigin {
    /// An embedded, read-only sound.
    Factory,
    /// A user sound stored in the project.
    Project,
    /// A sound stored outside the song in the user's library.
    Library,
}

impl CatalogOrigin {
    /// The origin label used when browsing sounds.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Factory => "factory",
            Self::Project => "project",
            Self::Library => "library",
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

impl<'a> CatalogId<'a> {
    /// A CLI reference that selects this row, even if a project sound shadows a factory name.
    pub fn reference(self) -> Cow<'a, str> {
        match self.origin {
            CatalogOrigin::Factory => format!("{FACTORY_PREFIX}{}", self.name).into(),
            CatalogOrigin::Project => self.name.into(),
            CatalogOrigin::Library => format!("{LIBRARY_PREFIX}{}", self.name).into(),
        }
    }
}

/// The type of sound an entry plays.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogKind {
    /// A pitched or percussive patch graph.
    Patch,
    /// A kit mapping receive notes to patch graphs.
    Kit,
}

/// Optional facets and search text shared by sound browsers.
#[derive(Clone, Copy, Debug, Default)]
pub struct CatalogFilter<'a> {
    /// Exact catalog category.
    pub category: Option<&'a str>,
    /// Playable sound kind.
    pub kind: Option<CatalogKind>,
    /// Sound namespace.
    pub origin: Option<CatalogOrigin>,
    /// Whitespace-separated terms to match in any of name, category or tags.
    pub search: Option<&'a str>,
}

/// How an entry should be previewed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PreviewPolicy {
    /// Use a melodic pitch from context, or fall back to the default note.
    Melodic,
    /// Preview a drum at its reference pitch, ignoring the track melody.
    FixedHit {
        /// The reference pitch of the hit.
        pitch: Pitch,
    },
    /// Use the fixed, tempo-independent `KitPreview` recipe.
    Kit,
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
    /// Returns the default patch note, or none for a pad-based preview.
    pub fn default_note(self) -> Option<PreviewNote> {
        self.note(None, None, None)
    }

    /// Fills omitted patch audition parameters. Kits use a separate preview recipe.
    pub fn note(
        self,
        pitch: Option<Pitch>,
        velocity: Option<u8>,
        length: Option<Ticks>,
    ) -> Option<PreviewNote> {
        let (default_pitch, default_length) = match self {
            Self::Melodic => (Pitch::MIDDLE_C, Ticks::BEAT),
            Self::FixedHit { pitch } => (pitch, Ticks::QUARTER_BEAT),
            Self::Kit => return None,
        };
        Some(PreviewNote {
            pitch: pitch.unwrap_or(default_pitch),
            velocity: velocity.unwrap_or(100),
            length: length.unwrap_or(default_length),
        })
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
    /// Sound category, absent for sounds created from scratch.
    pub category: Option<&'a str>,
    /// Descriptive keywords for the sound.
    pub tags: &'static [&'static str],
    /// Audition policy.
    pub preview: PreviewPolicy,
    /// The playable sound.
    pub payload: CatalogPayload<'a>,
}

impl<'a> CatalogEntry<'a> {
    /// Builds an entry for a patch without factory metadata.
    pub fn project_patch(origin: CatalogOrigin, patch: &'a Patch) -> Self {
        Self {
            id: CatalogId {
                origin,
                name: patch.name(),
            },
            category: patch.category.as_deref(),
            tags: &[],
            preview: PreviewPolicy::Melodic,
            payload: CatalogPayload::Patch(patch),
        }
    }

    /// Returns the name to show to a listener. Use `id.reference()` for playback or assignment.
    pub fn display_name(self) -> &'a str {
        self.id.name
    }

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

macro_rules! embedded_patch {
    ($name:literal, $category:literal, $tags:expr) => {
        patch(
            $name,
            $category,
            $tags,
            include_str!(concat!("../../../patches/", $name, ".json")),
        )
    };
}

macro_rules! embedded_drum {
    ($name:literal, $pitch:literal, $tags:expr) => {
        FactoryPatch {
            preview: PreviewPolicy::FixedHit {
                pitch: Pitch::from_midi($pitch),
            },
            ..embedded_patch!($name, "drums", $tags)
        }
    };
}

const FACTORY: &[FactoryPatch] = &[
    patch(
        INIT_NAME,
        "basic",
        &["saw"],
        include_str!("../../../patches/init.json"),
    ),
    embedded_patch!("pad", "pad", &["triangle", "reverb"]),
    embedded_patch!("sub-bass", "bass", &["sine", "sub"]),
    embedded_patch!("pluck", "pluck", &["triangle", "short"]),
    embedded_patch!("lead", "lead", &["square", "drive"]),
    embedded_patch!("keys", "keys", &["sine", "triangle", "delay"]),
    embedded_patch!("bass", "bass", &["saw", "lowpass", "drive", "short"]),
    embedded_drum!("kick", 31, &["short", "sine"]),
    embedded_drum!("snare", 50, &["dry", "noise"]),
    embedded_drum!("clap", 60, &["noise", "delay"]),
    embedded_drum!("rim", 82, &["bandpass"]),
    embedded_drum!("closed-hat", 79, &["hat", "short", "noise"]),
    embedded_drum!("open-hat", 82, &["hat", "long", "noise"]),
    embedded_drum!("tom", 43, &["triangle"]),
];

/// The embedded read-only patch graphs in catalog order.
pub fn factory_patches() -> &'static [Patch] {
    static PATCHES: LazyLock<Box<[Patch]>> = LazyLock::new(|| {
        FACTORY
            .iter()
            .map(|entry| {
                let mut patch: Patch =
                    serde_json::from_str(entry.graph).expect("the embedded factory patch is valid");
                patch.category = Some(entry.category.into());
                patch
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
        category: kit.category.as_deref(),
        tags: &["percussion", "pads"],
        preview: PreviewPolicy::Kit,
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

/// Validates an unqualified patch or kit name.
///
/// # Errors
/// Returns an error if the name is not valid for a sound.
pub fn check_sound_name(name: &str) -> Result<(), CommandError> {
    check_name("sound name", name)
}

/// Plans a writable copy of the selected note track's factory patch.
/// Returns the copy name and the commands to create and assign it, without editing the project.
pub fn factory_copy(project: &Project, track: &str) -> Option<(String, Vec<Command>)> {
    let sound = project.track_sound(project.note_track(track).ok()?)?;
    let (name, create) = project.factory_patch_new(sound.id)?;
    let assign = Command::TrackPatch {
        track: track.into(),
        patch: name.clone(),
    };
    Some((name, vec![create, assign]))
}

fn parse_reference(reference: &str) -> Option<(bool, &str)> {
    let qualified = reference.strip_prefix(FACTORY_PREFIX);
    let name = qualified.unwrap_or(reference);
    check_sound_name(name).ok()?;
    Some((qualified.is_some(), name))
}

// Catalog names, categories, and tags are lowercase ASCII. Only Unicode case
// folds with entirely ASCII output can match them; keep other characters so a
// term containing one still fails to match.
fn fold_search_for_ascii_metadata(search: &str) -> String {
    let mut folded = String::with_capacity(search.len());
    for ch in search.chars() {
        folded.push_str(match ch {
            'ß' | 'ẞ' => "ss",
            'ſ' => "s",
            'K' => "k",
            'ﬀ' => "ff",
            'ﬁ' => "fi",
            'ﬂ' => "fl",
            'ﬃ' => "ffi",
            'ﬄ' => "ffl",
            'ﬅ' | 'ﬆ' => "st",
            _ => {
                folded.push(ch.to_ascii_lowercase());
                continue;
            }
        });
    }
    folded
}

impl CatalogFilter<'_> {
    /// Filters any catalog iterator without changing its order.
    pub fn apply<'a, I: Iterator<Item = CatalogEntry<'a>>>(
        self,
        entries: I,
    ) -> impl Iterator<Item = CatalogEntry<'a>> {
        let search = fold_search_for_ascii_metadata(self.search.unwrap_or_default());
        entries.filter(move |entry| {
            self.category
                .is_none_or(|category| entry.category == Some(category))
                && self.kind.is_none_or(|kind| entry.kind() == kind)
                && self.origin.is_none_or(|origin| entry.id.origin == origin)
                && search.split_whitespace().all(|term| {
                    entry.id.name.contains(term)
                        || entry
                            .category
                            .is_some_and(|category| category.contains(term))
                        || entry.tags.iter().any(|tag| tag.contains(term))
                })
        })
    }
}

impl Project {
    fn project_entries(&self) -> impl Iterator<Item = CatalogEntry<'_>> {
        self.patches()
            .iter()
            .map(|patch| CatalogEntry::project_patch(CatalogOrigin::Project, patch))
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

    /// Matches all selected facets and all search terms, preserving catalog order.
    pub fn filter_catalog<'a, 'filter>(
        &'a self,
        filter: CatalogFilter<'filter>,
    ) -> impl Iterator<Item = CatalogEntry<'a>> + use<'a, 'filter> {
        filter.apply(self.catalog())
    }

    /// Plans a writable copy of a factory patch, without assigning it to a track or pad.
    pub fn factory_patch_new(&self, id: CatalogId<'_>) -> Option<(String, Command)> {
        if id.origin != CatalogOrigin::Factory {
            return None;
        }
        self.catalog_entry(id)?.patch()?;
        let name = (1..=self.catalog().count() + 1)
            .map(|n| format!("{}-{n}", id.name))
            .find(|name| self.find_sound(name).is_none())?;
        let create = Command::PatchNew {
            name: name.clone(),
            from: Some(id.reference().into_owned()),
        };
        Some((name, create))
    }

    /// Looks up a sound by its exact origin and name.
    pub fn catalog_entry(&self, id: CatalogId<'_>) -> Option<CatalogEntry<'_>> {
        match id.origin {
            CatalogOrigin::Factory => find_entry(factory_entries(factory_kits()), id),
            CatalogOrigin::Project => find_entry(self.project_entries(), id),
            CatalogOrigin::Library => None,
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

    /// Returns the shortest unambiguous reference, keeping the prefix for library entries.
    pub fn sound_reference<'a>(&self, id: CatalogId<'a>) -> Cow<'a, str> {
        if id.origin == CatalogOrigin::Library
            || (id.origin == CatalogOrigin::Factory
                && self
                    .catalog_entry(CatalogId {
                        origin: CatalogOrigin::Project,
                        name: id.name,
                    })
                    .is_some())
        {
            id.reference()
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
