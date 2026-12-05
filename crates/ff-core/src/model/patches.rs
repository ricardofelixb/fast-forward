use std::sync::Arc;

use super::Project;
use crate::{
    CommandError, Patch, init_patch,
    patch::{INIT, check_name, choices, invalid},
};

pub(super) fn default_patch() -> String {
    INIT.into()
}

impl Project {
    /// Returns editable project patches in creation order.
    pub fn patches(&self) -> &[Arc<Patch>] {
        &self.patches
    }

    /// Looks up a project or factory patch.
    ///
    /// # Errors
    /// Returns an error listing available patches if the name is missing.
    pub fn patch(&self, name: &str) -> Result<&Patch, CommandError> {
        if name == INIT {
            return Ok(init_patch());
        }
        self.patches
            .iter()
            .find(|patch| patch.name() == name)
            .map(Arc::as_ref)
            .ok_or_else(|| {
                invalid(format!(
                    "unknown patch {name:?}. Patches: {}",
                    choices(
                        std::iter::once(INIT).chain(self.patches.iter().map(|patch| patch.name()))
                    )
                ))
            })
    }

    fn vacant_patch(&self, name: &str) -> Result<(), CommandError> {
        check_name("patch name", name)?;
        if name == INIT {
            return Err(factory_error());
        }
        if self.patches.iter().any(|patch| patch.name() == name) {
            return Err(invalid(format!("patch {name:?} already exists")));
        }
        Ok(())
    }

    fn editable_patch(&self, name: &str) -> Result<usize, CommandError> {
        if name == INIT {
            return Err(factory_error());
        }
        self.patches
            .iter()
            .position(|patch| patch.name() == name)
            .ok_or_else(|| {
                self.patch(name)
                    .expect_err("the project patch lookup already found nothing")
            })
    }

    pub(super) fn patch_mut(&mut self, name: &str) -> Result<&mut Patch, CommandError> {
        let index = self.editable_patch(name)?;
        Ok(Arc::make_mut(&mut self.patches[index]))
    }

    pub(super) fn add_patch(
        &mut self,
        name: String,
        from: Option<&str>,
    ) -> Result<(), CommandError> {
        self.vacant_patch(&name)?;
        let patch = if let Some(source) = from {
            let mut patch = self.patch(source)?.clone();
            patch.name = name;
            patch
        } else {
            Patch::empty(name)
        };
        self.patches.push(Arc::new(patch));
        Ok(())
    }

    pub(super) fn rename_patch(&mut self, name: &str, new: String) -> Result<(), CommandError> {
        let index = self.editable_patch(name)?;
        self.vacant_patch(&new)?;
        for track in self.tracks.iter_mut().filter(|track| track.patch == name) {
            Arc::make_mut(track).patch.clone_from(&new);
        }
        Arc::make_mut(&mut self.patches[index]).name = new;
        Ok(())
    }

    pub(super) fn remove_patch(&mut self, name: &str) -> Result<(), CommandError> {
        let index = self.editable_patch(name)?;
        let tracks = self
            .tracks
            .iter()
            .filter(|track| track.patch == name)
            .map(|track| format!("{} ({})", track.id, track.name))
            .collect::<Vec<_>>();
        if !tracks.is_empty() {
            return Err(invalid(format!(
                "patch {name:?} is used by {}",
                tracks.join(", ")
            )));
        }
        self.patches.remove(index);
        Ok(())
    }
}

fn factory_error() -> CommandError {
    CommandError::new(
        "factory_patch",
        "init is a factory patch. Copy it first: ff patch new mypad --from init",
        "Edit the copy instead.",
    )
}
