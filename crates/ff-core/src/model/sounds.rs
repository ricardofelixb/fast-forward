use std::borrow::Cow;

use super::{Kit, Project, factory_kits};
use crate::{
    CommandError, Patch, factory_patches,
    patch::{choices, invalid},
};

const FACTORY: &str = "factory:";

/// A borrowed sound, either a playable graph or a map of pads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound<'a> {
    /// A single patch graph.
    Patch(&'a Patch),
    /// A kit mapping receive notes to patch graphs.
    Kit(&'a Kit),
}

impl<'a> Sound<'a> {
    /// Returns the sound's unqualified name.
    pub fn name(self) -> &'a str {
        match self {
            Self::Patch(patch) => patch.name(),
            Self::Kit(kit) => kit.name(),
        }
    }
}

/// Which collection owns a resolved sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundOrigin {
    /// A read-only, embedded sound.
    Factory,
    /// An editable sound saved in the project.
    Project,
}

/// The kind and origin of a reference after resolution.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedSound<'a> {
    /// The borrowed definition.
    pub sound: Sound<'a>,
    /// The collection it came from.
    pub origin: SoundOrigin,
}

impl Project {
    /// Lists embedded sounds followed by project sounds, in catalog order.
    pub fn sounds(&self) -> impl Iterator<Item = ResolvedSound<'_>> {
        factory_sounds().chain(self.project_sounds())
    }

    fn project_sounds(&self) -> impl Iterator<Item = ResolvedSound<'_>> {
        self.patches
            .iter()
            .map(|p| Sound::Patch(p))
            .chain(self.kits.iter().map(|k| Sound::Kit(k)))
            .map(|sound| ResolvedSound {
                sound,
                origin: SoundOrigin::Project,
            })
    }

    /// Resolves a bare name project-first, or `factory:<name>` in the factory only.
    ///
    /// # Errors
    /// Returns an error if no sound matches the reference.
    pub fn resolve_sound(&self, reference: &str) -> Result<ResolvedSound<'_>, CommandError> {
        self.find_sound(reference)
            .ok_or_else(|| self.unknown_sound(reference, "sound"))
    }

    pub(super) fn find_sound(&self, reference: &str) -> Option<ResolvedSound<'_>> {
        if reference.starts_with(FACTORY) {
            return find_factory(reference);
        }
        self.project_sounds()
            .find(|item| item.sound.name() == reference)
            .or_else(|| find_factory(reference))
    }

    /// Returns the shortest reference that selects this sound in the project.
    pub fn sound_reference<'a>(&self, item: ResolvedSound<'a>) -> Cow<'a, str> {
        let name = item.sound.name();
        if item.origin == SoundOrigin::Factory
            && self.project_sounds().any(|s| s.sound.name() == name)
        {
            format!("{FACTORY}{name}").into()
        } else {
            name.into()
        }
    }

    pub(super) fn unknown_sound(&self, reference: &str, kind: &str) -> CommandError {
        let names = self
            .sounds()
            .filter(|item| match kind {
                "patch" => matches!(item.sound, Sound::Patch(_)),
                _ => true,
            })
            .map(|item| self.sound_reference(item));
        let names = names.collect::<Vec<_>>();
        invalid(format!(
            "unknown {kind} {reference:?}. {}: {}",
            if kind == "patch" { "Patches" } else { "Sounds" },
            choices(names.iter().map(AsRef::as_ref))
        ))
    }
}

fn factory_sounds<'a>() -> impl Iterator<Item = ResolvedSound<'a>> {
    factory_patches()
        .iter()
        .map(Sound::Patch)
        .chain(factory_kits().iter().map(Sound::Kit))
        .map(|sound| ResolvedSound {
            sound,
            origin: SoundOrigin::Factory,
        })
}

pub(super) fn find_factory(reference: &str) -> Option<ResolvedSound<'static>> {
    let name = reference.strip_prefix(FACTORY).unwrap_or(reference);
    factory_sounds().find(|item| item.sound.name() == name)
}
