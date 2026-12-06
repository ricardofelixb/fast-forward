use std::{borrow::Cow, sync::LazyLock};

use serde::{Deserialize, Serialize};

use crate::{
    CommandError, Kit, Patch, Pitch, Project, Ticks,
    model::factory_kits,
    patch::{check_name, choices, invalid},
};

mod kit_preview;

pub use kit_preview::{KitHit, KitPreview};

pub(crate) const FACTORY_PREFIX: &str = "factory:";

/// The namespace a sound belongs to.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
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

impl<'a> CatalogId<'a> {
    /// A CLI reference that selects this row, even if a project sound shadows a factory name.
    pub fn reference(self) -> Cow<'a, str> {
        match self.origin {
            CatalogOrigin::Factory => format!("{FACTORY_PREFIX}{}", self.name).into(),
            CatalogOrigin::Project => self.name.into(),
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
    /// Sound category, absent for project patches.
    pub category: Option<&'static str>,
    /// Descriptive keywords for the sound.
    pub tags: &'static [&'static str],
    /// Audition policy.
    pub preview: PreviewPolicy,
    /// The playable sound.
    pub payload: CatalogPayload<'a>,
}

impl<'a> CatalogEntry<'a> {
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
            ..embedded_patch!($name, "drum", $tags)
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
    patch(
        "reed-bass",
        "bass",
        &["hollow", "square", "bandpass"],
        include_str!("../../../patches/reed-bass.json"),
    ),
    patch(
        "sinking-root",
        "bass",
        &["motion", "pitch fall"],
        include_str!("../../../patches/sinking-root.json"),
    ),
    patch(
        "felt-sub",
        "bass",
        &["sine", "soft"],
        include_str!("../../../patches/felt-sub.json"),
    ),
    patch(
        "bitten-low",
        "bass",
        &["driven", "short"],
        include_str!("../../../patches/bitten-low.json"),
    ),
    patch(
        "twin-grain",
        "bass",
        &["detuned", "saw"],
        include_str!("../../../patches/twin-grain.json"),
    ),
    patch(
        "hollow-step",
        "bass",
        &["hollow", "square", "gated"],
        include_str!("../../../patches/hollow-step.json"),
    ),
    patch(
        "round-knock",
        "bass",
        &["percussive", "triangle"],
        include_str!("../../../patches/round-knock.json"),
    ),
    patch(
        "slow-throat",
        "bass",
        &["motion", "filter swell"],
        include_str!("../../../patches/slow-throat.json"),
    ),
    patch(
        "restless-floor",
        "bass",
        &["motion", "lfo", "square"],
        include_str!("../../../patches/restless-floor.json"),
    ),
    patch(
        "narrow-beam",
        "lead",
        &["thin", "highpass", "saw"],
        include_str!("../../../patches/narrow-beam.json"),
    ),
    patch(
        "curled-wire",
        "lead",
        &["motion", "vibrato", "triangle"],
        include_str!("../../../patches/curled-wire.json"),
    ),
    patch(
        "split-flare",
        "lead",
        &["detuned", "saw", "square"],
        include_str!("../../../patches/split-flare.json"),
    ),
    patch(
        "dry-edge",
        "lead",
        &["driven", "rasp"],
        include_str!("../../../patches/dry-edge.json"),
    ),
    patch(
        "soft-spire",
        "lead",
        &["rounded", "slow attack"],
        include_str!("../../../patches/soft-spire.json"),
    ),
    patch(
        "pulse-thread",
        "lead",
        &["motion", "square", "tremolo"],
        include_str!("../../../patches/pulse-thread.json"),
    ),
    patch(
        "dusk-whistle",
        "lead",
        &["sine", "breath"],
        include_str!("../../../patches/dusk-whistle.json"),
    ),
    patch(
        "bent-glint",
        "lead",
        &["motion", "pitch envelope"],
        include_str!("../../../patches/bent-glint.json"),
    ),
    patch(
        "echo-ribbon",
        "lead",
        &["space", "delay"],
        include_str!("../../../patches/echo-ribbon.json"),
    ),
    embedded_patch!("chalk-tine", "keys", &["tine", "percussive"]),
    embedded_patch!("muted-prism", "keys", &["muted", "filter envelope"]),
    embedded_patch!("dry-reed", "keys", &["reed", "bandpass"]),
    embedded_patch!("twin-chime", "keys", &["chime", "detuned", "reverb"]),
    embedded_patch!("hollow-board", "keys", &["hollow", "sub"]),
    embedded_patch!("low-glass", "keys", &["glass", "drive"]),
    embedded_patch!("wavering-bell", "keys", &["vibrato", "bell"]),
    embedded_patch!("trailing-felt", "keys", &["echo", "delay"]),
    embedded_patch!("breathing-keys", "keys", &["breath", "noise", "reverb"]),
    embedded_patch!("pin-drop", "pluck", &["ping", "sine"]),
    embedded_patch!("clipped-string", "pluck", &["string", "filter envelope"]),
    embedded_patch!("cork-tick", "pluck", &["noise", "bandpass"]),
    embedded_patch!("paired-wire", "pluck", &["detuned", "saw", "triangle"]),
    embedded_patch!("amber-tooth", "pluck", &["drive", "sub"]),
    embedded_patch!("hollow-pin", "pluck", &["hollow", "bandpass"]),
    embedded_patch!("skipping-thread", "pluck", &["echo", "delay"]),
    embedded_patch!("drifting-pick", "pluck", &["pitch fall", "motion"]),
    embedded_patch!("fading-spark", "pluck", &["reverb", "highpass"]),
    embedded_patch!("veiled-sine", "pad", &["sine", "dry"]),
    embedded_patch!("muted-bank", "pad", &["filtered", "saw"]),
    embedded_patch!("quiet-reed", "pad", &["reed", "bandpass"]),
    embedded_patch!("split-horizon", "pad", &["layered", "swell", "reverb"]),
    embedded_patch!("velvet-stack", "pad", &["detuned", "saw"]),
    embedded_patch!("hollow-cloud", "pad", &["bandpass", "hollow", "reverb"]),
    embedded_patch!("slow-orbit", "pad", &["tremolo", "lfo", "reverb"]),
    embedded_patch!("shifting-mist", "pad", &["filter motion", "noise"]),
    embedded_patch!("trailing-glow", "pad", &["delay", "reverb", "swell"]),
    embedded_drum!("sinking-hide", 36, &["kick", "sine", "pitch fall"]),
    embedded_drum!("blunt-foot", 36, &["kick", "drive", "thump"]),
    embedded_drum!("ticking-root", 36, &["kick", "click", "sub"]),
    embedded_drum!("grain-snap", 38, &["snare", "noise", "crack"]),
    embedded_drum!("taut-shell", 38, &["snare", "ring", "body"]),
    embedded_drum!("brushed-rim", 38, &["snare", "brush", "soft"]),
    embedded_drum!("tight-fizz", 42, &["hat", "closed", "highpass"]),
    embedded_drum!("tilted-spray", 42, &["hat", "bandpass", "filter motion"]),
    embedded_drum!("hanging-silk", 42, &["hat", "open", "release"]),
    embedded_drum!("deep-clay", 45, &["tom", "low", "pitch fall"]),
    embedded_drum!("twin-skin", 45, &["tom", "dual", "resonant"]),
    embedded_drum!("dry-cup", 45, &["tom", "short", "hollow"]),
    embedded_drum!("wood-fleck", 60, &["percussion", "wood", "knock"]),
    embedded_drum!("sand-stitch", 60, &["percussion", "shaker", "noise"]),
    embedded_drum!("bright-rivet", 60, &["percussion", "metal", "ping"]),
    embedded_patch!("hit-studio-kick", "drum", &["kick", "short", "sine"]),
    embedded_patch!("hit-studio-snare", "drum", &["snare", "dry", "noise"]),
    embedded_patch!("hit-studio-closed-hat", "drum", &["hat", "short", "noise"]),
    embedded_patch!("hit-studio-rim", "drum", &["rim", "bandpass"]),
    embedded_patch!("hit-studio-clap", "drum", &["clap", "noise", "delay"]),
    embedded_patch!("hit-studio-tom", "drum", &["tom", "triangle"]),
    embedded_patch!("hit-studio-open-hat", "drum", &["hat", "long", "noise"]),
    embedded_patch!("hit-boom-kick", "drum", &["kick", "sub", "pitch fall"]),
    embedded_patch!("hit-boom-snare", "drum", &["snare", "soft", "sine"]),
    embedded_patch!("hit-boom-closed-hat", "drum", &["hat", "soft", "bandpass"]),
    embedded_patch!("hit-chip-kick", "drum", &["kick", "short", "square"]),
    embedded_patch!("hit-chip-snare", "drum", &["snare", "stepped", "bright"]),
    embedded_patch!("hit-chip-closed-hat", "drum", &["hat", "short", "square"]),
    embedded_patch!("hit-velvet-kick", "drum", &["kick", "muted", "triangle"]),
    embedded_patch!("hit-velvet-snare", "drum", &["snare", "brush", "lowpass"]),
    embedded_patch!(
        "hit-velvet-closed-hat",
        "drum",
        &["hat", "soft", "slow attack"]
    ),
    embedded_patch!("hit-punch-kick", "drum", &["kick", "short", "drive"]),
    embedded_patch!("hit-punch-snare", "drum", &["snare", "hard", "noise"]),
    embedded_patch!("hit-punch-closed-hat", "drum", &["hat", "short", "bright"]),
    embedded_patch!("hit-dust-kick", "drum", &["kick", "muted", "triangle"]),
    embedded_patch!("hit-dust-snare", "drum", &["snare", "dark", "bandpass"]),
    embedded_patch!("hit-dust-closed-hat", "drum", &["hat", "short", "bandpass"]),
    embedded_patch!("hit-metal-kick", "drum", &["kick", "ring", "sine"]),
    embedded_patch!("hit-metal-snare", "drum", &["snare", "ring", "noise"]),
    embedded_patch!(
        "hit-metal-closed-hat",
        "drum",
        &["hat", "metallic", "noise"]
    ),
    embedded_patch!("hit-glass-kick", "drum", &["kick", "light", "sine"]),
    embedded_patch!("hit-glass-snare", "drum", &["snare", "pitched", "bright"]),
    embedded_patch!("hit-glass-closed-hat", "drum", &["hat", "pitched", "long"]),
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
        category: Some("drum"),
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

fn parse_reference(reference: &str) -> Option<(bool, &str)> {
    let qualified = reference.strip_prefix(FACTORY_PREFIX);
    let name = qualified.unwrap_or(reference);
    check_name("sound name", name).ok()?;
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

    /// Matches all selected facets and all search terms, preserving catalog order.
    pub fn filter_catalog<'a, 'filter>(
        &'a self,
        filter: CatalogFilter<'filter>,
    ) -> impl Iterator<Item = CatalogEntry<'a>> + use<'a, 'filter> {
        let search = fold_search_for_ascii_metadata(filter.search.unwrap_or_default());
        self.catalog().filter(move |entry| {
            filter
                .category
                .is_none_or(|category| entry.category == Some(category))
                && filter.kind.is_none_or(|kind| entry.kind() == kind)
                && filter.origin.is_none_or(|origin| entry.id.origin == origin)
                && search.split_whitespace().all(|term| {
                    entry.id.name.contains(term)
                        || entry
                            .category
                            .is_some_and(|category| category.contains(term))
                        || entry.tags.iter().any(|tag| tag.contains(term))
                })
        })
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
