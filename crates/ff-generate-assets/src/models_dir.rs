//! User-level location of local generation models, separate from the runtime cache.

use std::{
    env, fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

use crate::cache;

/// The active model storage directory and whether the user selected it.
#[derive(Debug)]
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
    if let Some(file) = config_file() {
        match fs::read_to_string(&file) {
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
        path: cache::root()?.join("models"),
        configured: false,
    })
}

/// Save an existing directory as the location of local generation models.
///
/// # Errors
/// Returns an error if the directory is invalid or the setting cannot be saved.
pub fn set_models_dir(path: &Path) -> Result<ModelsDir> {
    let missing = || format!("{} is not an existing models directory", path.display());
    let path = path.canonicalize().with_context(missing)?;
    ensure!(path.is_dir(), "{}", missing());
    let value = path
        .to_str()
        .context("the canonical models directory must be UTF-8")?;
    let file = config_file().context("set XDG_CONFIG_HOME or HOME to save the models directory")?;
    save(&file, value).context("could not save the models directory setting")?;
    Ok(ModelsDir {
        path,
        configured: true,
    })
}

/// Forget the configured location without touching any models.
///
/// # Errors
/// Returns an error if the saved setting cannot be removed.
pub fn reset_models_dir() -> Result<()> {
    let Some(file) = config_file() else {
        return Ok(());
    };
    match fs::remove_file(file) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).context("could not reset the models directory setting"),
    }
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

fn save(file: &Path, value: &str) -> Result<()> {
    let parent = file
        .parent()
        .expect("the settings path includes its directory");
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(value.as_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist(file)?;
    Ok(())
}
