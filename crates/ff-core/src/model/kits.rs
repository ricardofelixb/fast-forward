use std::sync::{Arc, LazyLock};

mod file;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

use super::{Project, sounds::check_unique_names};
use crate::{
    CatalogId, CatalogOrigin, CatalogPayload, CommandError, Patch, Pitch,
    catalog::{FACTORY_PREFIX, resolve_factory},
    factory_patches,
    patch::{check_name, invalid},
};

/// A named map from receive notes to patch graphs and play pitches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "KitData")]
pub struct Kit {
    pub(super) name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) category: Option<String>,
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

    /// Finds a pad by its receive note or, failing pitch parsing, by its label (ASCII case-insensitive).
    ///
    /// # Errors
    /// Returns an error if no pad matches or if more than one pad shares the label.
    pub fn pad(&self, selector: &str) -> Result<&Pad, CommandError> {
        if let Ok(note) = selector.parse::<Pitch>() {
            return self.pad_index(note).map(|index| &self.pads[index]);
        }
        let mut matching = self
            .pads
            .iter()
            .filter(|pad| pad.label.eq_ignore_ascii_case(selector));
        let name = &self.name;
        let pad = matching.next().ok_or_else(|| {
            CommandError::new(
                "missing_pad",
                format!("Kit {name:?} has no pad labelled {selector:?}."),
                format!("Use fast-forward kit show {name} to list its pads."),
            )
        })?;
        if matching.next().is_some() {
            return Err(CommandError::new(
                "ambiguous_pad",
                format!("Kit {name:?} has more than one pad labelled {selector:?}."),
                "Select the pad by MIDI number or note name instead.",
            ));
        }
        Ok(pad)
    }

    pub(crate) fn pad_index(&self, note: Pitch) -> Result<usize, CommandError> {
        self.pads
            .binary_search_by_key(&note, |pad| pad.note)
            .map_err(|_insertion_point| {
                let name = &self.name;
                CommandError::new(
                    "missing_pad",
                    format!("Kit {name:?} has no pad at MIDI note {}.", note.midi()),
                    format!("Use fast-forward kit show {name} to list its pads."),
                )
            })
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
    category: Option<String>,
    pads: Vec<Pad>,
}

impl TryFrom<KitData> for Kit {
    type Error = CommandError;

    fn try_from(
        KitData {
            name,
            category,
            mut pads,
        }: KitData,
    ) -> Result<Self, Self::Error> {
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
        Ok(Self {
            name,
            category,
            pads,
        })
    }
}

pub(crate) fn factory_kits() -> &'static [Kit] {
    static KITS: LazyLock<Vec<Kit>> = LazyLock::new(|| {
        let definitions: &[&str] = &[
            include_str!("../../../../patches/drums.json"),
            #[cfg(test)]
            r#"{"name":"stub-rack","category":"drums","pads":[{"note":36,"label":"Kick","patch":"init","pitch":60}]}"#,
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

fn factory_pad_patch<'a>(
    kits: &'a [Kit],
    reference: &str,
) -> Result<(&'a Patch, CatalogId<'a>), CommandError> {
    let item = resolve_factory(kits, reference)
        .ok_or_else(|| invalid(format!("unknown factory patch {reference:?}")))?;
    let patch = item
        .patch()
        .ok_or_else(|| invalid(format!("{reference:?} is a kit, not a patch")))?;
    Ok((patch, item.id))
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
    pub fn pad_patch(&self, origin: CatalogOrigin, pad: &Pad) -> Result<&Patch, CommandError> {
        self.resolve_pad(origin, pad).map(|(patch, _)| patch)
    }

    /// Resolves a pad target and its exact catalog identity.
    ///
    /// # Errors
    /// Returns an error for a missing target or a reference to another kit.
    pub fn resolve_pad(
        &self,
        origin: CatalogOrigin,
        pad: &Pad,
    ) -> Result<(&Patch, CatalogId<'_>), CommandError> {
        match origin {
            CatalogOrigin::Factory => factory_pad_patch(factory_kits(), &pad.patch),
            CatalogOrigin::Project => self
                .resolve_patch(&pad.patch)
                .map(|(patch, id, _)| (patch, id)),
            CatalogOrigin::Library => Err(invalid("library sounds are not stored in the project")),
        }
    }

    /// Resolves a kit and its exact catalog identity.
    ///
    /// # Errors
    /// Returns an error for a missing kit or a reference to a patch.
    pub fn resolve_kit(&self, reference: &str) -> Result<(&Kit, CatalogId<'_>), CommandError> {
        let entry = self
            .find_sound(reference)
            .ok_or_else(|| self.unknown_sound(reference, "kit"))?;
        match entry.payload {
            CatalogPayload::Kit(kit) => Ok((kit, entry.id)),
            CatalogPayload::Patch(_) => {
                Err(invalid(format!("{reference:?} is a patch, not a kit")))
            }
        }
    }

    fn editable_kit(&self, name: &str) -> Result<usize, CommandError> {
        let (kit, id) = self.resolve_kit(name)?;
        if id.origin == CatalogOrigin::Factory {
            return Err(CommandError::new(
                "factory_kit",
                format!(
                    "{name} is a factory kit. Copy it first: fast-forward kit new mykit --from {name}"
                ),
                "Edit the copy instead.",
            ));
        }
        Ok(self
            .kits
            .iter()
            .position(|item| std::ptr::eq(item.as_ref(), kit))
            .expect("the resolver found a project kit"))
    }

    fn vacant_kit(&self, name: &str) -> Result<(), CommandError> {
        check_name("kit name", name)?;
        if self.find_sound(name).is_some() {
            return Err(invalid(format!("sound {name:?} already exists")));
        }
        Ok(())
    }

    pub(super) fn add_kit(&mut self, name: String, from: Option<&str>) -> Result<(), CommandError> {
        self.vacant_kit(&name)?;
        let mut copy = Kit {
            name,
            category: None,
            pads: Vec::new(),
        };
        if let Some(source) = from {
            let (kit, id) = self.resolve_kit(source)?;
            copy.category.clone_from(&kit.category);
            copy.pads.clone_from(&kit.pads);
            if id.origin == CatalogOrigin::Factory {
                for pad in &mut copy.pads {
                    // Keep the factory target even if a project sound later shadows it.
                    let (_, target) = self.resolve_pad(id.origin, pad)?;
                    pad.patch = format!("{FACTORY_PREFIX}{}", target.name);
                }
            }
        }
        self.kits.push(Arc::new(copy));
        Ok(())
    }

    pub(super) fn set_pad(
        &mut self,
        name: &str,
        note: Pitch,
        patch: String,
        pitch: Option<Pitch>,
        label: Option<String>,
    ) -> Result<(), CommandError> {
        let index = self.editable_kit(name)?;
        let target = self.patch(&patch)?;
        let kit = &self.kits[index];
        let mut pads = kit.pads.clone();
        if let Some(pad) = pads.iter_mut().find(|pad| pad.note == note) {
            pad.patch = patch;
            if let Some(pitch) = pitch {
                pad.pitch = pitch;
            }
            if let Some(label) = label {
                pad.label = label;
            }
        } else {
            pads.push(Pad {
                note,
                label: label.unwrap_or_else(|| target.name().into()),
                patch,
                pitch: pitch.unwrap_or(Pitch::MIDDLE_C),
            });
        }
        let updated = Kit::try_from(KitData {
            name: kit.name.clone(),
            category: kit.category.clone(),
            pads,
        })?;
        self.kits[index] = Arc::new(updated);
        Ok(())
    }

    pub(super) fn remove_pad(&mut self, name: &str, note: Pitch) -> Result<(), CommandError> {
        let index = self.editable_kit(name)?;
        let kit = &mut self.kits[index];
        let pad = kit.pad_index(note)?;
        Arc::make_mut(kit).pads.remove(pad);
        Ok(())
    }

    /// Renames a project kit and all of its track assignments.
    ///
    /// # Errors
    /// Returns an error if the kit is not editable or the new name is invalid or in use.
    pub fn rename_kit(&mut self, name: &str, new: String) -> Result<(), CommandError> {
        let index = self.editable_kit(name)?;
        self.vacant_kit(&new)?;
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
