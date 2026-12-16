//! Personal sound files, read at command boundaries and when a picker opens.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use ff_clap::{ClapError, Edit, Param, ParamLookup, ParamValue, Preset, PresetStatus, StateHandle};
use ff_core::{
    CatalogEntry, CatalogId, CatalogKind, CatalogOrigin, ClapSound, Command, CommandError,
    InsertKind, LIBRARY_PREFIX, Patch, PreparedClapEdit, Project, check_sound_name,
    split_param_target,
};
use serde_json::json;

use crate::{
    music_folder,
    query::{automation, plugin_params, plugin_target::Target},
};

/// One standalone patch or kit with its own bundled patches.
#[derive(Debug)]
pub(crate) struct Sound {
    pub project: Project,
    name: String,
    path: PathBuf,
}

impl Sound {
    pub(crate) fn entry(&self) -> CatalogEntry<'_> {
        let mut entry = self
            .project
            .catalog_entry(CatalogId {
                origin: CatalogOrigin::Project,
                name: &self.name,
            })
            .expect("the sound file supplied this sound");
        entry.id.origin = CatalogOrigin::Library;
        entry
    }
}

/// A snapshot of the personal library, including warnings about skipped files.
#[derive(Debug, Default)]
pub struct Library {
    sounds: BTreeMap<String, Sound>,
    warnings: Vec<String>,
}

impl Library {
    /// Reads the library without creating the folder. An absent folder is an empty library.
    pub fn read() -> Self {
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
            if let Err(error) = self.read_sound(&path) {
                self.warnings
                    .push(format!("Skipped {}: {error}", path.display()));
            }
        }
        self.warnings.sort_unstable();
        Ok(())
    }

    fn read_sound(&mut self, path: &Path) -> anyhow::Result<()> {
        if !fs::metadata(path)?.is_file() {
            anyhow::bail!("not a regular sound file");
        }
        let (name, project) = Project::load_sound_file(path)?;
        let sound = Sound {
            project,
            name,
            path: path.to_owned(),
        };
        if let Some(patch) = sound.entry().patch() {
            check_portable_samples(patch)?;
        }
        if self.sounds.contains_key(&sound.name) {
            anyhow::bail!("duplicate library sound {:?}", sound.name);
        }
        self.sounds.insert(sound.name.clone(), sound);
        Ok(())
    }

    /// Browses the library in name order.
    pub fn entries(&self) -> impl Iterator<Item = CatalogEntry<'_>> {
        self.sounds.values().map(Sound::entry)
    }

    /// Files or folders that could not be read.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub(crate) fn sound(&self, reference: &str) -> Result<&Sound, CommandError> {
        reference
            .strip_prefix(LIBRARY_PREFIX)
            .and_then(|name| self.sounds.get(name))
            .ok_or_else(|| {
                CommandError::new(
                    "library_sound",
                    format!("unknown library sound {reference:?}"),
                    "Use fast-forward patch list --origin library to find available sounds.",
                )
            })
    }
}

pub(crate) fn removal(command: &Command) -> Option<(CatalogKind, &str)> {
    let (kind, reference) = match command {
        Command::PatchRemove { name } => (CatalogKind::Patch, name.as_str()),
        Command::KitRemove { kit } => (CatalogKind::Kit, kit.as_str()),
        _ => return None,
    };
    reference
        .starts_with(LIBRARY_PREFIX)
        .then_some((kind, reference))
}

pub(crate) fn remove(kind: CatalogKind, reference: &str) -> Result<(), CommandError> {
    let library = Library::read();
    let sound = library.sound(reference)?;
    if sound.entry().kind() != kind {
        let kind = match kind {
            CatalogKind::Patch => "patch",
            CatalogKind::Kit => "kit",
        };
        return Err(CommandError::new(
            "library_kind",
            format!("{reference:?} is not a library {kind}."),
            "Use the remove command for the sound's kind.",
        ));
    }
    fs::remove_file(&sound.path).map_err(|error| {
        CommandError::new(
            "library_remove",
            format!("could not remove library sound {reference:?}: {error}"),
            "Check that the Sounds folder is writable.",
        )
    })
}

pub(crate) fn prepare(
    project: &mut Project,
    command: &mut Command,
    live: impl FnOnce(&Project, &str, &ClapSound) -> Option<StateHandle>,
) -> Result<(), CommandError> {
    let live = |id: &str, sound: &ClapSound| live(project, id, sound);
    let reference = match command {
        Command::AutomationSet {
            track,
            target,
            param,
            ..
        } if split_param_target(target).is_some() => {
            *param = automation::prepare_target(project.control_owner(track)?, target, live)?;
            return Ok(());
        }
        Command::AutomationMove { track, target, .. }
        | Command::AutomationEnable { track, target, .. }
        | Command::AutomationRemove { track, target, .. }
        | Command::AutomationClear { track, target, .. }
            if split_param_target(target).is_some() =>
        {
            automation::prepare_target(project.control_owner(track)?, target, live)?;
            return Ok(());
        }
        Command::TrackPlugin { track, plugin } => {
            return prepare_plugin(project, track, plugin);
        }
        Command::InsertAdd {
            track,
            kind: InsertKind::Clap,
            plugin: Some(plugin),
        } => {
            project.track(track)?;
            return prepare_effect(plugin);
        }
        Command::ReturnEffectAdd {
            ret,
            plugin: Some(plugin),
            ..
        } => {
            project.return_bus(ret)?;
            return prepare_effect(plugin);
        }
        Command::MasterEffectAdd {
            plugin: Some(plugin),
            ..
        } => {
            return prepare_effect(plugin);
        }
        Command::PluginParamSet {
            target,
            param,
            value,
            text,
            state,
        } => {
            let target = Target::resolve(project, target)?;
            let sound = target.require_sound()?;
            *state = Some(prepare_param_state(
                &target,
                sound,
                param,
                param_edit(param, value, *text)?,
            )?);
            return Ok(());
        }
        Command::PluginPresetLoad {
            target,
            preset,
            state,
        } => {
            *state = Some(prepare_preset_state(
                &Target::resolve(project, target)?,
                preset,
            )?);
            return Ok(());
        }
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
    let sound = library.sound(reference)?;
    project.reuse_portable_sound(&sound.project)?;
    reference.clone_from(&sound.name);
    Ok(())
}

fn prepare_plugin(project: &Project, track: &str, plugin: &str) -> Result<(), CommandError> {
    if project.note_track(track)?.clap_id() == Some(plugin) {
        return Ok(());
    }
    let instruments = ff_clap::installed_instruments().map_err(|error| {
        CommandError::new(
            "clap_discovery",
            format!("could not list installed CLAP instruments: {error}"),
            "Check the plugin search paths and restart the session.",
        )
    })?;
    if !instruments.iter().any(|descriptor| descriptor.id == plugin) {
        return Err(CommandError::new(
            "clap_instrument_not_found",
            format!("{plugin:?} is not an installed CLAP instrument."),
            "Use a descriptor ID from fast-forward plugin list.",
        ));
    }
    Ok(())
}

fn prepare_effect(plugin: &str) -> Result<(), CommandError> {
    let plugins = ff_clap::installed_plugins().map_err(|error| {
        CommandError::new(
            "clap_discovery",
            format!("could not list installed CLAP effects: {error}"),
            "Check the plugin search paths and restart the session.",
        )
    })?;
    if !plugins
        .iter()
        .any(|descriptor| descriptor.id == plugin && descriptor.is_effect())
    {
        return Err(CommandError::new(
            "clap_effect_not_found",
            format!("{plugin:?} is not an installed CLAP effect."),
            "Use a descriptor ID from fast-forward plugin list --kind effect.",
        ));
    }
    Ok(())
}

fn prepare_preset_state(
    target: &Target<'_>,
    selector: &str,
) -> Result<PreparedClapEdit, CommandError> {
    let sound = target.require_sound()?;
    let plugin = sound.clap_id();
    let id = target.id();
    let unsupported = || {
        let kind = target.kind();
        CommandError::new(
            "presets_unsupported",
            format!("{id}: CLAP {kind} {plugin:?} does not support preset loading."),
            "Use a plugin that supports preset loading and provides discovery or has a registered preset folder.",
        )
    };
    let (status, warning) = crate::preset_folders::index(plugin, false);
    let index = match status.map_err(|error| target.unavailable(plugin, error))? {
        PresetStatus::Complete(index) => index,
        PresetStatus::Unsupported => return Err(unsupported()),
        PresetStatus::Pending(_) => unreachable!("a blocking preset lookup waits for the index"),
    };
    let load_error = |error| match error {
        ClapError::NoPresetLoad => unsupported(),
        ClapError::PresetLoadFailed(message) => CommandError::new(
            "preset_load_failed",
            message,
            "Check that the preset is still available and can be loaded by the plugin.",
        ),
        error => target.unavailable(plugin, error),
    };
    let preset = match select_preset(id, &index.presets, selector) {
        Ok(preset) => preset,
        Err(error) => {
            // Discovery alone does not guarantee support. Probe only when we won't load a preset.
            ff_clap::require_preset_load(plugin).map_err(load_error)?;
            return Err(error);
        }
    };
    let edited = ff_clap::edit_state(
        plugin,
        sound.state().map(AsRef::as_ref),
        Edit::Preset {
            location: preset.location.clone(),
            load_key: preset.load_key.clone(),
        },
    )
    .map_err(load_error)?;
    let reply = target.reply(
        plugin,
        json!({"preset": {
            "name": preset.name, "ref": preset.reference,
            "category": preset.category, "collection": preset.collection,
        }}),
    );
    Ok(PreparedClapEdit {
        bytes: edited.bytes.into(),
        reply: crate::preset_folders::with_warning(reply, warning),
    })
}

fn select_preset<'a>(
    id: &str,
    presets: &'a [Preset],
    selector: &str,
) -> Result<&'a Preset, CommandError> {
    if let Some(preset) = presets.iter().find(|preset| preset.reference == selector) {
        return Ok(preset);
    }
    let name = selector.to_lowercase();
    let mut matches = presets
        .iter()
        .filter(|preset| preset.name.to_lowercase() == name);
    let first = matches.next().ok_or_else(|| {
        CommandError::new(
            "unknown_preset",
            format!("{id}: no CLAP preset matches {selector:?}."),
            "Use plugin preset list to find the ref or name.",
        )
    })?;
    if let Some(second) = matches.next() {
        let refs: Vec<_> = [first, second]
            .into_iter()
            .chain(matches)
            .map(|preset| preset.reference.as_str())
            .collect();
        return Err(CommandError::new(
            "preset_not_unique",
            format!(
                "{id}: {selector:?} matches multiple CLAP presets: {}.",
                refs.join(", ")
            ),
            "Use one of the preset refs.",
        )
        .with_details(json!({"candidates": refs})));
    }
    Ok(first)
}

pub(crate) fn param_edit(selector: &str, input: &str, text: bool) -> Result<Edit, CommandError> {
    let value = if text {
        ParamValue::Text(input.to_owned())
    } else {
        ParamValue::Plain(input.parse().map_err(|_error| {
            CommandError::new(
                "param_text",
                format!("{input:?} is not a plain CLAP parameter value."),
                "Pass a number in the plugin's units, or add --text to let the plugin parse it.",
            )
        })?)
    };
    Ok(Edit::ParamBySelector {
        selector: selector.into(),
        value,
    })
}

pub(crate) fn prepare_param_state(
    target: &Target<'_>,
    sound: &ClapSound,
    selector: &str,
    edit: Edit,
) -> Result<PreparedClapEdit, CommandError> {
    let plugin = sound.clap_id();
    let edited = ff_clap::edit_state(plugin, sound.state().map(AsRef::as_ref), edit)
        .map_err(|error| param_edit_error(target, plugin, selector, error))?;
    let (param, previous) = edited.params.expect("a parameter edit returns readback");
    Ok(param_result(
        target,
        plugin,
        edited.bytes.into(),
        &param,
        &previous,
    ))
}

pub(crate) fn param_result(
    target: &Target<'_>,
    plugin: &str,
    bytes: Arc<[u8]>,
    param: &Param,
    previous: &Param,
) -> PreparedClapEdit {
    PreparedClapEdit {
        bytes,
        reply: target.reply(
            plugin,
            json!({
                "param": plugin_params::row(param),
                "previous": {"value": previous.value, "text": previous.text},
            }),
        ),
    }
}

pub(crate) fn param_edit_error(
    target: &Target<'_>,
    plugin: &str,
    selector: &str,
    error: ClapError,
) -> CommandError {
    let id = target.id();
    let message = || format!("{id}: {error}.");
    match error {
        ClapError::NoParams => plugin_params::no_params(target, plugin),
        ClapError::ParamLookup(error) => plugin_params::lookup_error(id, selector, error),
        ClapError::UnknownParam(_) => {
            plugin_params::lookup_error(id, selector, ParamLookup::Unknown)
        }
        ClapError::ParamRange { min, max } => CommandError::new(
            "param_range",
            message(),
            "Pass a value within the plugin's parameter range.",
        )
        .with_details(json!({"min": min, "max": max})),
        ClapError::ParamText => CommandError::new(
            "param_text",
            message(),
            "Use text the plugin recognizes or pass a plain number without --text.",
        ),
        ClapError::ReadOnly(_) => CommandError::new(
            "param_read_only",
            message(),
            "Use plugin param list to find writable parameters.",
        ),
        _ => target.unavailable(plugin, error),
    }
}

fn folder() -> io::Result<PathBuf> {
    music_folder().map(|base| base.join("Sounds"))
}

/// Selects the destination and whether its existing contents may be replaced.
pub(crate) fn export_target(name: &str, replace: bool) -> Result<(PathBuf, bool), CommandError> {
    check_sound_name(name)?;
    if let Some(sound) = Library::read().sounds.remove(name) {
        return if replace {
            Ok((sound.path, true))
        } else {
            Err(name_conflict(name))
        };
    }
    let path = folder().and_then(|folder| {
        fs::create_dir_all(&folder)?;
        Ok((folder.join(format!("{name}.json")), false))
    });
    path.map_err(|error| {
        CommandError::new(
            "library_folder",
            format!("cannot create the sound library: {error}"),
            "Check that the Music folder is writable, or pass a filename.",
        )
    })
}

fn name_conflict(name: &str) -> CommandError {
    CommandError::new(
        "library_exists",
        format!("The sound library already has an entry for {name:?}."),
        "Use --replace to update an existing library sound, or --as NAME to save under a different name.",
    )
}

/// The filename is occupied but does not resolve to the requested library sound.
pub(crate) fn file_conflict(name: &str) -> CommandError {
    CommandError::new(
        "library_file_exists",
        format!("The sound library already has a file named {name}.json."),
        "Use --as NAME to save the library copy under a different name.",
    )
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
