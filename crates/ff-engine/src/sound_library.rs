//! Personal sound files, read only at the command boundary.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use ff_core::{CatalogEntry, CatalogOrigin, Command, CommandError, LIBRARY_PREFIX, Patch, Project};

use crate::music_folder;

/// A snapshot of the personal library, including warnings about skipped files.
#[derive(Debug, Default)]
pub(crate) struct Library {
    patches: BTreeMap<String, Patch>,
    warnings: Vec<String>,
}

impl Library {
    /// Reads the library without creating the folder. An absent folder is an empty library.
    pub(crate) fn read() -> Self {
        let mut library = Self::default();
        if let Err(error) = library.read_folder() {
            library
                .warnings
                .push(format!("Could not read the sound library: {error}"));
        }
        library
    }

    fn read_folder(&mut self) -> io::Result<()> {
        let folder = folder()?;
        let files = match fs::read_dir(folder) {
            Ok(files) => files,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        let mut paths = Vec::new();
        for file in files {
            match file {
                Ok(file) => {
                    let path = file.path();
                    if path.extension().is_some_and(|ext| ext == "json") {
                        paths.push(path);
                    }
                }
                Err(error) => self
                    .warnings
                    .push(format!("Could not read a sound library entry: {error}")),
            }
        }
        paths.sort_unstable();
        for path in paths {
            if let Err(error) = self.read_patch(&path) {
                self.warnings
                    .push(format!("Skipped {}: {error}", path.display()));
            }
        }
        self.warnings.sort_unstable();
        Ok(())
    }

    fn read_patch(&mut self, path: &Path) -> anyhow::Result<()> {
        if !fs::metadata(path)?.is_file() {
            anyhow::bail!("not a regular sound file");
        }
        let patch = Patch::load(path)?;
        check_portable_samples(&patch)?;
        let name = patch.name();
        if self.patches.contains_key(name) {
            anyhow::bail!("duplicate library patch {name:?}");
        }
        self.patches.insert(name.to_owned(), patch);
        Ok(())
    }

    /// Browses the library in name order.
    pub(crate) fn entries(&self) -> impl Iterator<Item = CatalogEntry<'_>> {
        self.patches
            .values()
            .map(|patch| CatalogEntry::uncategorized_patch(CatalogOrigin::Library, patch))
    }

    /// Files or folders that could not be read.
    pub(crate) fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub(crate) fn patch(&self, reference: &str) -> Result<&Patch, CommandError> {
        let patch = reference
            .strip_prefix(LIBRARY_PREFIX)
            .and_then(|name| self.patches.get(name));
        patch.ok_or_else(|| {
            CommandError::new(
                "library_sound",
                format!("unknown library patch {reference:?}"),
                "Use fast-forward patch list --origin library to find available patches.",
            )
        })
    }
}

pub(crate) fn prepare(project: &mut Project, command: &mut Command) -> Result<(), CommandError> {
    let reference = match command {
        Command::TrackPatch { patch, .. }
        | Command::TrackAdd {
            patch: Some(patch), ..
        }
        | Command::KitPadSet { patch, .. }
            if patch.starts_with(LIBRARY_PREFIX) =>
        {
            patch
        }
        _ => return Ok(()),
    };
    let library = Library::read();
    let patch = library.patch(reference)?;
    project.reuse_library_patch(patch)?;
    patch.name().clone_into(reference);
    Ok(())
}

fn folder() -> io::Result<PathBuf> {
    music_folder().map(|base| base.join("Sounds"))
}

pub(crate) fn export_path(name: &str) -> Result<PathBuf, CommandError> {
    let path = folder().and_then(|folder| {
        fs::create_dir_all(&folder)?;
        Ok(folder.join(format!("{name}.json")))
    });
    path.map_err(|error| {
        CommandError::new(
            "library_folder",
            format!("cannot create the sound library: {error}"),
            "Check that the Music folder is writable, or pass a filename.",
        )
    })
}

pub(crate) fn check_portable_samples(patch: &Patch) -> Result<(), CommandError> {
    if let Some(sample) = patch.external_sample() {
        return Err(CommandError::new(
            "library_sample_file",
            format!(
                "patch {:?} uses non-factory sample {sample:?}",
                patch.name()
            ),
            "Sound library files do not bundle audio files. Use a factory sample instead.",
        ));
    }
    Ok(())
}
