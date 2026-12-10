use std::{collections::BTreeSet, sync::Arc};

use super::{Project, Track, TrackKind, TrackSound, patches::default_patch};
use crate::{CatalogEntry, CommandError, catalog::INIT, patch::invalid};

impl Project {
    /// Looks up a track's native catalog entry, if it has one.
    pub fn track_sound(&self, track: &Track) -> Option<CatalogEntry<'_>> {
        self.find_sound(track.patch()?)
    }

    pub(super) fn default_track_patch(&self, kind: TrackKind) -> String {
        match kind {
            TrackKind::Notes => default_patch(),
            TrackKind::Audio => self.sound_reference(INIT).into_owned(),
        }
    }

    // These helpers take the name of an already-resolved project sound. Only
    // an exact bare reference can resolve to it; factory references stay put.
    pub(super) fn rename_project_track_refs(&mut self, name: &str, new: &str) {
        for track in self
            .tracks
            .iter_mut()
            .filter(|track| track.patch() == Some(name))
        {
            Arc::make_mut(track).patch = TrackSound::Native(new.to_owned());
        }
    }

    pub(super) fn rename_patch_refs(&mut self, name: &str, new: &str) {
        self.rename_project_track_refs(name, new);
        for kit in &mut self.kits {
            if kit.pads.iter().any(|pad| pad.patch == name) {
                for pad in &mut Arc::make_mut(kit).pads {
                    if pad.patch == name {
                        new.clone_into(&mut pad.patch);
                    }
                }
            }
        }
    }

    // A copied library sound may share a name with one in the factory.
    pub(super) fn preserve_factory_references(&mut self, name: &str) {
        let reference = format!("factory:{name}");
        if self.find_sound(&reference).is_some() {
            self.rename_patch_refs(name, &reference);
        }
    }

    pub(super) fn check_project_sound_unused(
        &self,
        kind: &str,
        name: &str,
        other_users: impl Iterator<Item = String>,
    ) -> Result<(), CommandError> {
        let users: Vec<_> = self
            .tracks
            .iter()
            .filter(|track| track.patch() == Some(name))
            .map(|track| format!("{} ({})", track.id, track.name))
            .chain(other_users)
            .collect();
        if users.is_empty() {
            Ok(())
        } else {
            Err(invalid(format!(
                "{kind} {name:?} is used by {}",
                users.join(", ")
            )))
        }
    }
}

pub(super) fn check_unique_names<'a>(
    names: impl Iterator<Item = &'a str>,
) -> Result<(), CommandError> {
    let mut seen = BTreeSet::new();
    for name in names {
        if !seen.insert(name) {
            return Err(invalid(format!("duplicate sound name {name:?}")));
        }
    }
    Ok(())
}
