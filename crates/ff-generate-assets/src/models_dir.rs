//! User-level location of local generation models, separate from the runtime cache.

use std::{
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

use crate::cache;

/// The active model storage directory and whether the user selected it.
#[derive(Debug, PartialEq, Eq)]
pub struct ModelsDir {
    /// Base directory containing model IDs and their revisions.
    pub path: PathBuf,
    /// True if this path came from the user setting rather than the cache default.
    pub configured: bool,
}

/// Find the active models directory without creating it or downloading anything.
///
/// # Errors
/// Returns an error if the setting cannot be read or the default cache cannot be located.
pub fn models_dir() -> Result<ModelsDir> {
    resolve(config_file().as_deref(), || {
        Ok(cache::root()?.join("models"))
    })
}

fn config_file() -> Option<PathBuf> {
    let absolute = |key| {
        env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let base =
        absolute("XDG_CONFIG_HOME").or_else(|| absolute("HOME").map(|p| p.join(".config")))?;
    Some(base.join("fast-forward/models-dir"))
}

fn resolve(config: Option<&Path>, default: impl FnOnce() -> Result<PathBuf>) -> Result<ModelsDir> {
    if let Some(file) = config {
        match fs::read_to_string(file) {
            Ok(value) => {
                let path = PathBuf::from(value);
                ensure!(
                    path.is_absolute(),
                    "{} must contain an absolute models directory",
                    file.display()
                );
                return Ok(ModelsDir {
                    path,
                    configured: true,
                });
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("could not read the models directory setting"),
        }
    }
    Ok(ModelsDir {
        path: default()?,
        configured: false,
    })
}
