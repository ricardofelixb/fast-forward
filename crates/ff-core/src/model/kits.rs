use std::sync::{Arc, LazyLock};

#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

use super::{
    Project, ResolvedSound, Sound, SoundOrigin,
    sounds::{check_unique_names, find_factory},
};
use crate::{
    CommandError, Patch, Pitch, factory_patches,
    patch::{check_name, invalid},
};

/// A named map from receive notes to patch graphs and play pitches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "KitData")]
pub struct Kit {
    pub(super) name: String,
    pub(super) pads: Vec<Pad>,
}

impl Kit {
    /// Returns the sound name used in assignments.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the pads in ascending receive-note order.
    pub fn pads(&self) -> &[Pad] {
        &self.pads
    }
}

/// One playable pad in a kit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pad {
    /// The note that triggers the pad.
    pub note: Pitch,
    /// The pad's display label.
    pub label: String,
    /// The reference to a patch graph.
    pub patch: String,
    /// The pitch passed to the graph.
    pub pitch: Pitch,
}

#[derive(Deserialize)]
struct KitData {
    name: String,
    pads: Vec<Pad>,
}

impl TryFrom<KitData> for Kit {
    type Error = CommandError;

    fn try_from(KitData { name, mut pads }: KitData) -> Result<Self, Self::Error> {
        check_name("kit name", &name)?;
        if pads.len() > 8 {
            return Err(invalid(format!("kit {name:?} can have at most 8 pads")));
        }
        pads.sort_unstable_by_key(|pad| pad.note);
        if let Some(pair) = pads.windows(2).find(|pair| pair[0].note == pair[1].note) {
            return Err(invalid(format!(
                "kit {name:?} has duplicate receive note {}",
                pair[0].note.midi()
            )));
        }
        for pad in &pads {
            if !(1..=32).contains(&pad.label.chars().count()) {
                return Err(invalid(format!(
                    "kit {name:?}, pad {}: label must have 1 to 32 characters",
                    pad.note.midi()
                )));
            }
        }
        Ok(Self { name, pads })
    }
}

/// Returns the read-only embedded kits in catalog order.
pub fn factory_kits() -> &'static [Kit] {
    static KITS: LazyLock<Vec<Kit>> = LazyLock::new(|| {
        let definitions: &[&str] = &[
            #[cfg(test)]
            r#"{"name":"stub-rack","pads":[{"note":36,"label":"Kick","patch":"init","pitch":60}]}"#,
        ];
        let kits: Vec<_> = definitions
            .iter()
            .map(|data| serde_json::from_str(data).expect("embedded kits have valid pads"))
            .collect();
        validate_factory_kits(&kits).expect("embedded kits have unique names and factory targets");
        kits
    });
    &KITS
}

fn validate_factory_kits(kits: &[Kit]) -> Result<(), CommandError> {
    check_unique_names(
        factory_patches()
            .iter()
            .map(Patch::name)
            .chain(kits.iter().map(Kit::name)),
    )?;
    for kit in kits {
        for pad in kit.pads() {
            factory_pad_patch(kits, &pad.patch)?;
        }
    }
    Ok(())
}

fn factory_pad_patch<'a>(kits: &'a [Kit], reference: &str) -> Result<&'a Patch, CommandError> {
    match find_factory(kits, reference) {
        Some(ResolvedSound {
            sound: Sound::Patch(patch),
            ..
        }) => Ok(patch),
        Some(_) => Err(invalid(format!("{reference:?} is a kit, not a patch"))),
        None => Err(invalid(format!("unknown factory patch {reference:?}"))),
    }
}

impl Project {
    /// Returns project kits in creation order.
    pub fn kits(&self) -> &[Arc<Kit>] {
        &self.kits
    }

    /// Resolves a pad target. Factory kits can only refer to factory graphs.
    ///
    /// # Errors
    /// Returns an error for a missing target or a reference to another kit.
    pub fn pad_patch(&self, origin: SoundOrigin, pad: &Pad) -> Result<&Patch, CommandError> {
        match origin {
            SoundOrigin::Factory => factory_pad_patch(factory_kits(), &pad.patch),
            SoundOrigin::Project => self.patch(&pad.patch),
        }
    }

    fn editable_kit(&self, name: &str) -> Result<usize, CommandError> {
        match self.resolve_sound(name)? {
            ResolvedSound {
                sound: Sound::Kit(_),
                origin: SoundOrigin::Project,
            } => Ok(self
                .kits
                .iter()
                .position(|kit| kit.name() == name)
                .expect("the resolver found a project kit")),
            ResolvedSound {
                sound: Sound::Kit(_),
                origin: SoundOrigin::Factory,
            } => Err(CommandError::new(
                "factory_kit",
                format!("{name} is a factory kit."),
                "Edit a project copy instead.",
            )),
            ResolvedSound {
                sound: Sound::Patch(_),
                ..
            } => Err(invalid(format!("{name:?} is a patch, not a kit"))),
        }
    }

    /// Renames a project kit and all of its track assignments.
    ///
    /// # Errors
    /// Returns an error if the kit is not editable or the new name is invalid or in use.
    pub fn rename_kit(&mut self, name: &str, new: String) -> Result<(), CommandError> {
        let index = self.editable_kit(name)?;
        check_name("kit name", &new)?;
        if self.find_sound(&new).is_some() {
            return Err(invalid(format!("sound {new:?} already exists")));
        }
        self.rename_project_track_refs(name, &new);
        Arc::make_mut(&mut self.kits[index]).name = new;
        Ok(())
    }

    /// Removes an unassigned project kit.
    ///
    /// # Errors
    /// Returns an error if the kit is not editable or is assigned to any track.
    pub fn remove_kit(&mut self, name: &str) -> Result<(), CommandError> {
        let index = self.editable_kit(name)?;
        self.check_project_sound_unused("kit", name, std::iter::empty())?;
        self.kits.remove(index);
        Ok(())
    }
}
