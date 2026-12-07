use std::{path::Path, sync::Arc};

use super::Project;
use crate::{
    BlockKind, CatalogEntry, CatalogId, CatalogKind, CatalogOrigin, CatalogPayload, CommandError,
    Patch, PreviewPolicy,
    catalog::INIT_NAME,
    patch::{check_name, invalid},
};

pub(super) fn default_patch() -> String {
    INIT_NAME.into()
}

impl Project {
    /// Returns editable project patches in creation order.
    pub fn patches(&self) -> &[Arc<Patch>] {
        &self.patches
    }

    /// Looks up a graph using the common sound resolver.
    ///
    /// # Errors
    /// Returns an error if the reference is missing or resolves to a kit.
    pub fn patch(&self, name: &str) -> Result<&Patch, CommandError> {
        self.resolve_patch(name).map(|(patch, _, _)| patch)
    }

    /// Resolves a patch graph, its exact catalog identity and its preview policy.
    ///
    /// # Errors
    /// Returns an error if the reference is missing or resolves to a kit.
    pub fn resolve_patch(
        &self,
        name: &str,
    ) -> Result<(&Patch, CatalogId<'_>, PreviewPolicy), CommandError> {
        match self.find_sound(name) {
            Some(CatalogEntry {
                payload: CatalogPayload::Patch(patch),
                id,
                preview,
                ..
            }) => Ok((patch, id, preview)),
            Some(_) => Err(CommandError::new(
                "invalid_command",
                format!(
                    "{name:?} is a kit, not a patch. Use fast-forward kit show {name} to find the patch assigned to a pad."
                ),
                "Pass a pad's patch reference instead.",
            )),
            None => Err(self.unknown_sound(name, "patch")),
        }
    }

    fn vacant_patch(&self, name: &str) -> Result<(), CommandError> {
        check_name("patch name", name)?;
        match self.find_sound(name) {
            Some(entry)
                if entry.id.origin == CatalogOrigin::Factory
                    && entry.kind() == CatalogKind::Patch =>
            {
                Err(factory_error(name))
            }
            Some(_) => Err(invalid(format!("sound {name:?} already exists"))),
            None => Ok(()),
        }
    }

    fn editable_patch(&self, name: &str) -> Result<usize, CommandError> {
        let (patch, id, _) = self.resolve_patch(name)?;
        if id.origin == CatalogOrigin::Factory {
            return Err(factory_error(name));
        }
        Ok(self
            .patches
            .iter()
            .position(|item| std::ptr::eq(item.as_ref(), patch))
            .expect("the resolver found a project patch"))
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
                "Use a sampler block ID from fast-forward patch show.",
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
        if self.find_sound(patch.name()).is_some() {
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

    /// Copies a library patch into the project or reuses an identical copy.
    ///
    /// # Errors
    /// Leaves the project unchanged if a different project sound has this name.
    pub fn reuse_library_patch(&mut self, patch: &Patch) -> Result<(), CommandError> {
        let name = patch.name();
        if let Some(entry) = self.catalog_entry(CatalogId {
            origin: CatalogOrigin::Project,
            name,
        }) {
            return if entry.patch() == Some(patch) {
                Ok(())
            } else {
                Err(CommandError::new(
                    "library_conflict",
                    format!("library patch {name:?} differs from the project sound."),
                    "Rename the project sound and try again.",
                ))
            };
        }
        self.preserve_factory_references(name);
        self.patches.push(Arc::new(patch.clone()));
        Ok(())
    }

    pub(super) fn rename_patch(&mut self, name: &str, new: String) -> Result<(), CommandError> {
        let index = self.editable_patch(name)?;
        self.vacant_patch(&new)?;
        self.rename_patch_refs(name, &new);
        Arc::make_mut(&mut self.patches[index]).name = new;
        Ok(())
    }

    pub(super) fn remove_patch(&mut self, name: &str) -> Result<(), CommandError> {
        let index = self.editable_patch(name)?;
        let pads = self.kits.iter().flat_map(|kit| {
            kit.pads()
                .iter()
                .filter(move |pad| pad.patch == name)
                .map(|pad| format!("kit {:?} pad {}", kit.name(), pad.note.midi()))
        });
        self.check_project_sound_unused("patch", name, pads)?;
        self.patches.remove(index);
        Ok(())
    }
}

fn factory_error(name: &str) -> CommandError {
    CommandError::new(
        "factory_patch",
        format!(
            "{name} is a factory patch. Copy it first: fast-forward patch new mypad --from {name}"
        ),
        "Edit the copy instead.",
    )
}
