use std::{path::Path, sync::Arc};

use super::Project;
use crate::{
    BlockKind, CommandError, Patch, factory_patches,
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
        if let Some(patch) = factory_patch(name) {
            return Ok(patch);
        }
        self.project_patch_index(name)
            .map(|index| self.patches[index].as_ref())
            .ok_or_else(|| {
                invalid(format!(
                    "unknown patch {name:?}. Patches: {}",
                    choices(
                        factory_patches()
                            .iter()
                            .map(Patch::name)
                            .chain(self.patches.iter().map(|patch| patch.name()))
                    )
                ))
            })
    }

    fn project_patch_index(&self, name: &str) -> Option<usize> {
        self.patches.iter().position(|patch| patch.name() == name)
    }

    fn vacant_patch(&self, name: &str) -> Result<(), CommandError> {
        check_name("patch name", name)?;
        if factory_patch(name).is_some() {
            return Err(factory_error(name));
        }
        if self.project_patch_index(name).is_some() {
            return Err(invalid(format!("patch {name:?} already exists")));
        }
        Ok(())
    }

    fn editable_patch(&self, name: &str) -> Result<usize, CommandError> {
        if factory_patch(name).is_some() {
            return Err(factory_error(name));
        }
        self.project_patch_index(name).ok_or_else(|| {
            self.patch(name)
                .expect_err("the project patch lookup already found nothing")
        })
    }

    /// Checks that the target is a sampler in an editable project patch.
    ///
    /// # Errors
    /// Returns an error for factory patches, missing patches or blocks, and non-samplers.
    pub fn check_sampler(&self, patch: &str, block: &str) -> Result<(), CommandError> {
        let patch = &self.patches[self.editable_patch(patch)?];
        if patch.blocks()[patch.block_index(block)?].kind() != BlockKind::Sampler {
            return Err(CommandError::new(
                "invalid_command",
                format!("{block} is not a sampler block."),
                "Use a sampler block ID from ff patch show.",
            ));
        }
        Ok(())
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

    pub(super) fn import_patch(
        &mut self,
        file: &Path,
        name: Option<String>,
    ) -> Result<(), CommandError> {
        let mut patch = Patch::load(file)?;
        if let Some(name) = name {
            patch.name = name;
        }
        check_name("patch name", patch.name())?;
        if factory_patch(patch.name()).is_some() || self.project_patch_index(patch.name()).is_some()
        {
            return Err(CommandError::new(
                "patch_exists",
                format!(
                    "patch {:?} already exists; use --as to choose another name",
                    patch.name()
                ),
                "Pass --as NAME to import under another name.",
            ));
        }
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

fn factory_patch(name: &str) -> Option<&'static Patch> {
    factory_patches().iter().find(|patch| patch.name() == name)
}

fn factory_error(name: &str) -> CommandError {
    CommandError::new(
        "factory_patch",
        format!("{name} is a factory patch. Copy it first: ff patch new mypad --from {name}"),
        "Edit the copy instead.",
    )
}
