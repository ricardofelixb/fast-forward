use std::{fs, io::Write, path::Path, sync::Arc};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Kit, Project, check_name, check_unique_names, factory_kits, factory_pad_patch};
use crate::{
    CatalogOrigin, CatalogPayload, CommandError, Patch, catalog::FACTORY_PREFIX, write_atomic,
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
    fn load(path: &Path) -> Result<Self, CommandError> {
        let file_error = |message: String| {
            CommandError::new(
                "kit_file",
                format!("cannot import {}: {message}", path.display()),
                "Pass a version 1 file created by fast-forward kit export.",
            )
        };
        let data = fs::read(path).map_err(|err| file_error(err.to_string()))?;
        let file: KitFile<String, Value> =
            serde_json::from_slice(&data).map_err(|err| file_error(err.to_string()))?;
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
}

impl Project {
    /// Exports a kit and its project patches without overwriting an existing file.
    ///
    /// # Errors
    /// Returns an error for unresolved sounds, non-factory sample files, or failed writes.
    pub fn export_kit(&self, reference: &str, path: &Path) -> Result<(), CommandError> {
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
        let file = KitFile {
            format: FORMAT,
            format_version: VERSION,
            contents: KitContents { kit, patches },
        };
        write_atomic(path, false, |writer| {
            serde_json::to_writer_pretty(&mut *writer, &file)?;
            writer.write_all(b"\n")
        })
        .map_err(|err| {
            CommandError::new(
                "kit_export",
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
        let KitContents { mut kit, patches } = KitContents::load(path)?;
        if let Some(name) = name {
            kit.name = name;
        }
        check_name("kit name", kit.name())?;
        if self.find_sound(kit.name()).is_some() {
            return Err(CommandError::new(
                "kit_exists",
                format!("sound {:?} already exists", kit.name()),
                "Pass --as NAME to choose a different kit name.",
            ));
        }
        check_unique_names(std::iter::once(kit.name()).chain(patches.iter().map(Patch::name)))?;
        for pad in &kit.pads {
            if pad.patch.starts_with(FACTORY_PREFIX) {
                factory_pad_patch(factory_kits(), &pad.patch)?;
            } else if !patches.iter().any(|patch| patch.name() == pad.patch) {
                return Err(CommandError::new(
                    "kit_file",
                    format!("kit file is missing bundled patch {:?}", pad.patch),
                    "Export the kit again from the source project.",
                ));
            }
        }
        let mut added = Vec::new();
        for patch in patches {
            check_portable_samples(&patch)?;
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
    if let Some(sample) = patch
        .blocks()
        .iter()
        .filter_map(crate::Block::sample)
        .find(|sample| !sample.starts_with(FACTORY_PREFIX))
    {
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
