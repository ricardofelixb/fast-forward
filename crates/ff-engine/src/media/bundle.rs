use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use ff_core::{CommandError, Project, write_atomic};

use super::{import::same_bytes, references};

pub(crate) fn save_with_audio(project: &Project, old: Option<&Path>, file: &Path) -> Result<usize> {
    let pending = plan_copies(project, old, file)?;
    let mut copied = Vec::new();
    let mut created_dirs = Vec::new();
    let result = (|| {
        for copy in pending {
            if copy.write(&mut created_dirs)? {
                copied.push(copy.target);
            }
        }
        project
            .save(file)
            .with_context(|| format!("could not save {}", file.display()))?;
        Ok(copied.len())
    })();
    if result.is_err() {
        for target in copied {
            drop(fs::remove_file(target));
        }
        for dir in created_dirs.into_iter().rev() {
            drop(fs::remove_dir(dir));
        }
    }
    result
}

fn create_copy_dirs(dir: &Path, created: &mut Vec<PathBuf>) -> io::Result<()> {
    let missing: Vec<_> = dir.ancestors().take_while(|path| !path.is_dir()).collect();
    for path in missing.into_iter().rev() {
        match fs::create_dir(path) {
            Ok(()) => created.push(path.to_owned()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => (),
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

struct AudioCopy<'a> {
    reference: &'a str,
    source: PathBuf,
    target: PathBuf,
}

impl AudioCopy<'_> {
    fn write(&self, created_dirs: &mut Vec<PathBuf>) -> Result<bool, CommandError> {
        let error = |error| copy_error(self.reference, &error);
        create_copy_dirs(parent(&self.target), created_dirs).map_err(error)?;
        let copy = write_atomic(&self.target, false, |output| {
            io::copy(&mut File::open(&self.source)?, output)
        });
        match copy {
            Ok(_) => Ok(true),
            // Someone may have created the target since preflight. Never replace it.
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                if needs_copy(self.reference, &self.source, &self.target)? {
                    Err(error(err))
                } else {
                    Ok(false)
                }
            }
            Err(err) => Err(error(err)),
        }
    }
}

fn plan_copies<'a>(
    project: &'a Project,
    old: Option<&Path>,
    file: &Path,
) -> Result<Vec<AudioCopy<'a>>, CommandError> {
    // Check every target before creating any files or folders.
    let dir = parent(file);
    let dest = dir.canonicalize().ok();
    let from = old.map(parent);
    let same_dir = from.is_some_and(|from| from == dir || is_same_dir(from, dest.as_deref()));
    let aliases_save = |path: &Path| {
        path == file
            || (path.file_name() == file.file_name() && is_same_dir(parent(path), dest.as_deref()))
    };
    let mut pending = Vec::new();
    for reference in references(project).into_keys() {
        let target = dir.join(reference);
        let source = from.map(|from| from.join(reference));
        if aliases_save(&target) || source.as_deref().is_some_and(aliases_save) {
            return Err(conflict(reference));
        }
        let Some(source) = source.filter(|_| !same_dir) else {
            continue;
        };
        match fs::metadata(&source) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(copy_error(reference, &error)),
        }
        if needs_copy(reference, &source, &target)? {
            pending.push(AudioCopy {
                reference,
                source,
                target,
            });
        }
    }
    Ok(pending)
}

fn is_same_dir(dir: &Path, canonical: Option<&Path>) -> bool {
    canonical.is_some_and(|canonical| dir.canonicalize().is_ok_and(|dir| dir == canonical))
}

fn parent(file: &Path) -> &Path {
    file.parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn needs_copy(reference: &str, source: &Path, target: &Path) -> Result<bool, CommandError> {
    match fs::symlink_metadata(target) {
        Ok(meta) => {
            if meta.is_file()
                && same_bytes(source, target).map_err(|error| copy_error(reference, &error))?
            {
                Ok(false)
            } else {
                Err(conflict(reference))
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(copy_error(reference, &error)),
    }
}

fn conflict(reference: &str) -> CommandError {
    CommandError::new(
        "audio_conflict",
        format!("{reference} already exists in the new folder with different contents."),
        "Move it away or save into an empty folder.",
    )
}

fn copy_error(reference: &str, error: &io::Error) -> CommandError {
    CommandError::new(
        "audio_copy_failed",
        format!("cannot copy {reference}: {error}"),
        "Check that the project folder and its audio folder are writable.",
    )
}
