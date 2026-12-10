//! User-level preset folder registrations, independent of the project.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use anyhow::{Context, Result, ensure};
use ff_core::{CommandError, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::audio::user_config_file;

const FILE: &str = "preset-folders.json";
const VERSION: u32 = 1;
static EDIT: Mutex<()> = Mutex::new(());

#[derive(Deserialize, Serialize)]
struct Settings {
    version: u32,
    folders: BTreeMap<String, PathBuf>,
}

fn read(path: &Path) -> Result<Settings> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Settings {
                version: VERSION,
                folders: BTreeMap::new(),
            });
        }
        Err(error) => return Err(error.into()),
    };
    let settings: Settings = serde_json::from_slice(&bytes)?;
    ensure!(
        settings.version == VERSION,
        "unsupported version {}",
        settings.version
    );
    ensure!(
        settings.folders.values().all(|path| path.is_absolute()),
        "preset folder paths must be absolute"
    );
    Ok(settings)
}

fn read_or_empty(path: Option<&Path>) -> (BTreeMap<String, PathBuf>, Option<String>) {
    match path.map(read) {
        None => (BTreeMap::new(), None),
        Some(Ok(settings)) => (settings.folders, None),
        Some(Err(error)) => (
            BTreeMap::new(),
            Some(format!("Could not read {FILE}: {error}")),
        ),
    }
}

pub(crate) fn index(
    plugin: &str,
    no_wait: bool,
) -> (
    Result<ff_clap::PresetStatus, ff_clap::ClapError>,
    Option<String>,
) {
    let (folders, warning) = read_or_empty(user_config_file(FILE).as_deref());
    let status = ff_clap::preset_index(plugin, folders.get(plugin).map(PathBuf::as_path), no_wait);
    (status, warning)
}

pub(crate) fn with_warning(mut reply: Value, warning: Option<String>) -> Value {
    if let Some(warning) = warning {
        reply["warnings"] = json!([warning]);
    }
    reply
}

pub(crate) fn list() -> Value {
    let (folders, warning) = read_or_empty(user_config_file(FILE).as_deref());
    let rows: Vec<_> = folders.into_iter().map(|(plugin, folder)| {
        json!({"plugin": plugin, "folder": folder, "exists": folder.is_dir()})
    }).collect();
    with_warning(json!({"folders": rows}), warning)
}

pub(crate) fn set(plugin: &str, folder: &Path) -> Result<Value> {
    let folder = folder
        .canonicalize()
        .ok()
        .filter(|path| path.is_dir())
        .ok_or_else(|| {
            CommandError::new(
                "preset_folder_missing",
                format!("{} is not an existing preset folder.", folder.display()),
                "Pass the path of an existing directory.",
            )
        })?;
    // A symlink can resolve to a path the JSON setting cannot represent.
    ensure!(
        folder.to_str().is_some(),
        "the canonical preset folder must be UTF-8"
    );
    edit(plugin, |folders| {
        folders.insert(plugin.into(), folder.clone());
        Ok(folder)
    })
}

pub(crate) fn remove(plugin: &str) -> Result<Value> {
    edit(plugin, |folders| {
        folders.remove(plugin).ok_or_else(|| {
            CommandError::new(
                "unknown_preset_folder",
                format!("No preset folder is registered for {plugin:?}."),
                "Use plugin preset folder list to see registered folders.",
            )
            .into()
        })
    })
}

fn edit(
    plugin: &str,
    change: impl FnOnce(&mut BTreeMap<String, PathBuf>) -> Result<PathBuf>,
) -> Result<Value> {
    let _guard = EDIT.lock().unwrap_or_else(PoisonError::into_inner);
    let path =
        user_config_file(FILE).context("set XDG_CONFIG_HOME or HOME to save preset folders")?;
    let (mut folders, warning) = read_or_empty(Some(&path));
    let folder = change(&mut folders)?;
    fs::create_dir_all(path.parent().expect("settings path includes its directory"))
        .context("could not create the settings folder")?;
    let settings = Settings {
        version: VERSION,
        folders,
    };
    write_atomic(&path, true, |file| -> Result<()> {
        Ok(serde_json::to_writer(file, &settings)?)
    })
    .context("could not save preset folders")?;
    ff_clap::invalidate_preset_index(plugin);
    Ok(with_warning(
        json!({"plugin": plugin, "folder": folder}),
        warning,
    ))
}
