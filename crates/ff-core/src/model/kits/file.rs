use std::{
    fs,
    io::{ErrorKind, Write},
    path::Path,
    sync::Arc,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Kit, Project, check_name, check_unique_names, factory_kits, factory_pad_patch};
use crate::{
    CatalogEntry, CatalogId, CatalogOrigin, CatalogPayload, CommandError, Patch,
    catalog::FACTORY_PREFIX, write_atomic,
};

const FORMAT: &str = "fast-forward-kit";
const VERSION: u32 = 1;

#[derive(Deserialize, Serialize)]
struct KitFile<F, T> {
    format: F,
    format_version: u32,
    #[serde(flatten)]
    contents: T,
}

#[derive(Deserialize, Serialize)]
struct KitContents<P> {
    kit: Kit,
    patches: Vec<P>,
}

impl KitContents<Patch> {
    fn decode(path: &Path, data: &[u8]) -> Result<Self, CommandError> {
        let file_error = |message: String| kit_file_error(path, &message);
        let file: KitFile<String, Value> =
            serde_json::from_slice(data).map_err(|err| file_error(err.to_string()))?;
        if file.format != FORMAT {
            return Err(file_error(format!(
                "not a Fast Forward kit (format: {:?})",
                file.format
            )));
        }
        if file.format_version != VERSION {
            return Err(file_error(format!(
                "unsupported kit format version {}; expected {VERSION}",
                file.format_version
            )));
        }
        serde_json::from_value(file.contents).map_err(|err| file_error(err.to_string()))
    }

    fn validate(&self) -> Result<(), CommandError> {
        check_unique_names(
            std::iter::once(self.kit.name()).chain(self.patches.iter().map(Patch::name)),
        )?;
        for pad in &self.kit.pads {
            if pad.patch.starts_with(FACTORY_PREFIX) {
                factory_pad_patch(factory_kits(), &pad.patch)?;
            } else if !self.patches.iter().any(|patch| patch.name() == pad.patch) {
                return Err(CommandError::new(
                    "kit_file",
                    format!("kit file is missing bundled patch {:?}", pad.patch),
                    "Export the kit again from the source project.",
                ));
            }
        }
        self.patches.iter().try_for_each(check_portable_samples)
    }
}

fn kit_file_error(path: &Path, message: &str) -> CommandError {
    CommandError::new(
        "kit_file",
        format!("cannot import {}: {message}", path.display()),
        "Pass a version 1 file created by fast-forward kit export.",
    )
}

#[derive(Deserialize)]
struct Header {
    format: String,
}

impl Project {
    /// Reads a patch or kit file into an isolated project and returns the main sound's name.
    ///
    /// # Errors
    /// Returns an error for damaged files or invalid kit dependencies.
    pub fn load_sound_file(path: &Path) -> Result<(String, Self), CommandError> {
        let data =
            fs::read(path).map_err(|err| CommandError::patch_file(path, &err.to_string()))?;
        let header: Header = serde_json::from_slice(&data)
            .map_err(|err| CommandError::patch_file(path, &err.to_string()))?;
        let mut source = Self::new("Library sound");
        let name = if header.format == FORMAT {
            let bundle = KitContents::decode(path, &data)?;
            bundle.validate()?;
            let name = bundle.kit.name().to_owned();
            source.kits.push(Arc::new(bundle.kit));
            source
                .patches
                .extend(bundle.patches.into_iter().map(Arc::new));
            name
        } else {
            let patch = Patch::decode_file(path, &data)?;
            let name = patch.name().to_owned();
            source.patches.push(Arc::new(patch));
            name
        };
        Ok((name, source))
    }

    /// Copies a sound from `load_sound_file`, reusing identical project sounds.
    ///
    /// # Errors
    /// Leaves the destination unchanged if any project name conflicts.
    pub fn reuse_portable_sound(&mut self, source: &Self) -> Result<(), CommandError> {
        let mut added_patches = Vec::new();
        let mut added_kits = Vec::new();
        for patch in &source.patches {
            if !self.has_identical_sound(patch.name(), |entry| entry.patch() == Some(patch))? {
                added_patches.push(Arc::clone(patch));
            }
        }
        for kit in &source.kits {
            if !self.has_identical_sound(kit.name(), |entry| {
                matches!(entry.payload, CatalogPayload::Kit(old) if self.same_portable_kit(old, kit))
            })? {
                added_kits.push(Arc::clone(kit));
            }
        }
        for name in added_patches
            .iter()
            .map(|patch| patch.name())
            .chain(added_kits.iter().map(|kit| kit.name()))
        {
            self.preserve_factory_references(name);
        }
        self.patches.extend(added_patches);
        self.kits.extend(added_kits);
        Ok(())
    }

    fn same_portable_kit(&self, old: &Kit, bundle: &Kit) -> bool {
        old.category == bundle.category
            && old.pads.len() == bundle.pads.len()
            && old.pads.iter().zip(&bundle.pads).all(|(left, right)| {
                left.note == right.note
                    && left.label == right.label
                    && left.pitch == right.pitch
                    && self
                        .resolve_pad(CatalogOrigin::Project, left)
                        .is_ok_and(|(_, id)| id.reference() == right.patch)
            })
    }

    fn has_identical_sound(
        &self,
        name: &str,
        equal: impl FnOnce(CatalogEntry<'_>) -> bool,
    ) -> Result<bool, CommandError> {
        match self.catalog_entry(CatalogId {
            origin: CatalogOrigin::Project,
            name,
        }) {
            None => Ok(false),
            Some(entry) if equal(entry) => Ok(true),
            Some(_) => Err(CommandError::new(
                "library_conflict",
                format!("library sound {name:?} differs from the project sound."),
                "Rename the project sound and try again.",
            )),
        }
    }

    /// Exports a kit and its project patches without overwriting an existing file.
    ///
    /// # Errors
    /// Returns an error for unresolved sounds, non-factory sample files, or failed writes.
    pub fn export_kit(&self, reference: &str, path: &Path) -> Result<(), CommandError> {
        self.export_kit_as(reference, path, None, false)
    }

    /// Exports a kit with an optional new name and file replacement, without changing the project.
    ///
    /// # Errors
    /// Returns an error for invalid names, unportable kits, or failed writes.
    pub fn export_kit_as(
        &self,
        reference: &str,
        path: &Path,
        name: Option<&str>,
        replace: bool,
    ) -> Result<(), CommandError> {
        let (kit, id) = self.resolve_kit(reference)?;
        let mut kit = kit.clone();
        let mut patches: Vec<&Patch> = Vec::new();
        for pad in &mut kit.pads {
            let (patch, target) = self.resolve_pad(id.origin, pad)?;
            pad.patch = target.reference().into_owned();
            if target.origin == CatalogOrigin::Project
                && !patches.iter().any(|known| known.name() == target.name)
            {
                check_portable_samples(patch)?;
                patches.push(patch);
            }
        }
        if let Some(name) = name {
            check_name("kit name", name)?;
            check_unique_names(std::iter::once(name).chain(patches.iter().map(|p| p.name())))?;
            kit.name = name.into();
        }
        let file = KitFile {
            format: FORMAT,
            format_version: VERSION,
            contents: KitContents { kit, patches },
        };
        write_atomic(path, replace, |writer| {
            serde_json::to_writer_pretty(&mut *writer, &file)?;
            writer.write_all(b"\n")
        })
        .map_err(|err| {
            CommandError::new(
                if err.kind() == ErrorKind::AlreadyExists {
                    "kit_file_exists"
                } else {
                    "kit_export"
                },
                format!("could not export kit to {}: {err}", path.display()),
                "Use a new filename in a writable directory.",
            )
        })
    }

    pub(in crate::model) fn import_kit(
        &mut self,
        path: &Path,
        name: Option<String>,
    ) -> Result<(), CommandError> {
        let data = fs::read(path).map_err(|err| kit_file_error(path, &err.to_string()))?;
        let mut bundle = KitContents::decode(path, &data)?;
        if let Some(name) = name {
            check_name("kit name", &name)?;
            bundle.kit.name = name;
        }
        if self.find_sound(bundle.kit.name()).is_some() {
            return Err(CommandError::new(
                "kit_exists",
                format!("sound {:?} already exists", bundle.kit.name()),
                "Pass --as NAME to choose a different kit name.",
            ));
        }
        bundle.validate()?;
        let KitContents { kit, patches } = bundle;
        let mut added = Vec::new();
        for patch in patches {
            if let Some(existing) = self.find_sound(patch.name()) {
                if existing.id.origin == CatalogOrigin::Project
                    && matches!(existing.payload, CatalogPayload::Patch(graph) if graph == &patch)
                {
                    continue;
                }
                return Err(CommandError::new(
                    "patch_exists",
                    format!(
                        "bundled patch {:?} conflicts with an existing sound",
                        patch.name()
                    ),
                    "Rename the conflicting project sound or use a kit with different patch names.",
                ));
            }
            added.push(Arc::new(patch));
        }
        self.patches.extend(added);
        self.kits.push(Arc::new(kit));
        Ok(())
    }
}

fn check_portable_samples(patch: &Patch) -> Result<(), CommandError> {
    if let Some(sample) = patch.external_sample() {
        return Err(CommandError::new(
            "kit_sample_file",
            format!(
                "patch {:?} uses non-factory sample {sample:?}",
                patch.name()
            ),
            "Kit files do not bundle sample files. Use a factory sample instead.",
        ));
    }
    Ok(())
}
