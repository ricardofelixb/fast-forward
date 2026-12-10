use std::{
    env,
    ffi::{CStr, CString, OsStr},
    fs,
    os::unix::ffi::OsStrExt,
    path::Path,
};

use clack_extensions::preset_discovery::prelude::*;
use clack_plugin::prelude::{HostMainThreadHandle, PluginError};

use super::SYSTEM_ROOT;

type Program = (&'static CStr, &'static CStr, f64);

pub(super) const SYNTH: &[Program] = &[(c"Quiet", c"quiet", 0.25), (c"Loud", c"loud", 1.0)];
pub(super) const ECHO: &[Program] = &[(c"Short", c"short", 0.2), (c"Long", c"long", 0.85)];

pub(super) fn load(
    host: HostMainThreadHandle<'_>,
    location: Location<'_>,
    key: Option<&CStr>,
    programs: &[Program],
    max: f64,
    apply: impl FnOnce(f64),
) -> Result<(), PluginError> {
    let extension = host.get_extension::<HostPresetLoad>();
    match load_value(location, key, programs, max) {
        Ok(value) => {
            apply(value);
            if location == Location::Plugin
                && let Some(extension) = extension
            {
                extension.loaded(&host, location, key);
            }
            Ok(())
        }
        Err(message) => {
            if let Some(extension) = extension {
                extension.on_error(&host, location, key, 0, Some(message));
            }
            Err(PluginError::Message("fixture rejected the preset"))
        }
    }
}

fn load_value(
    location: Location<'_>,
    key: Option<&CStr>,
    programs: &[Program],
    max: f64,
) -> Result<f64, &'static CStr> {
    match location {
        Location::Plugin => programs
            .iter()
            .find(|(_, known, _)| Some(*known) == key)
            .map(|(_, _, level)| *level)
            .ok_or(c"unknown built-in fixture preset"),
        Location::File { path } => {
            let content = fs::read_to_string(OsStr::from_bytes(path.to_bytes()))
                .map_err(|_error| c"could not read fixture preset")?;
            content
                .lines()
                .nth(2)
                .and_then(|line| line.parse().ok())
                .filter(|level| (0.0..=max).contains(level))
                .ok_or(c"invalid fixture preset level")
        }
    }
}

pub(super) type Discovery = PresetDiscoveryFactoryWrapper<Factory>;

pub(super) fn factory() -> Discovery {
    Discovery::new(Factory(ProviderDescriptor::new(
        "ff.fixture.presets",
        "Fixture Presets",
    )))
}

pub(super) struct Factory(ProviderDescriptor);

impl PresetDiscoveryFactoryImpl for Factory {
    fn provider_count(&self) -> u32 {
        1
    }

    fn provider_descriptor(&self, index: u32) -> Option<&ProviderDescriptor> {
        (index == 0).then_some(&self.0)
    }

    fn create_provider<'a>(
        &'a self,
        indexer: IndexerInfo<'a>,
        id: &CStr,
    ) -> Option<ProviderInstance<'a>> {
        (self.0.id() == Some(id)).then(|| ProviderInstance::new(indexer, &self.0, declare))
    }
}

const PACK: &CStr = c"fixture-pack";

fn declare(mut indexer: Indexer<'_>) -> Result<FixturePresets, PluginError> {
    indexer.declare_filetype(FileType {
        name: c"Fixture Preset",
        description: None,
        file_extension: Some(c"ffpreset"),
    })?;
    if let Some(root) = env::var_os(SYSTEM_ROOT) {
        let path = Path::new(&root).join("presets");
        if path.is_dir() {
            let path = CString::new(path.as_os_str().as_bytes())?;
            indexer.declare_location(LocationInfo {
                name: c"On Disk",
                flags: Flags::IS_USER_CONTENT,
                location: Location::File { path: &path },
            })?;
        }
    }
    indexer.declare_location(LocationInfo {
        name: c"Built-in",
        flags: Flags::IS_FACTORY_CONTENT,
        location: Location::Plugin,
    })?;
    indexer.declare_soundpack(Soundpack {
        flags: Flags::IS_FACTORY_CONTENT,
        id: PACK,
        name: c"Fixture Pack",
        description: None,
        homepage_url: None,
        vendor: None,
        image_path: None,
        release_timestamp: None,
    })?;
    Ok(FixturePresets)
}

struct FixturePresets;

impl ProviderImpl<'_> for FixturePresets {
    fn get_metadata(
        &mut self,
        location: Location<'_>,
        receiver: &mut MetadataReceiver<'_>,
    ) -> Result<(), PluginError> {
        match location {
            Location::Plugin => {
                for (id, feature, programs) in [
                    (c"ff.fixture", c"Dynamics", SYNTH),
                    (c"ff.effect", c"Delay", ECHO),
                ] {
                    for &(name, key, _) in programs {
                        receiver
                            .begin_preset(Some(name), Some(key))?
                            .add_plugin_id(UniversalPluginId::clap(id))
                            .add_feature(feature);
                        if key == c"quiet" {
                            receiver.set_soundpack_id(PACK);
                        }
                    }
                }
            }
            Location::File { path } => {
                let content = fs::read_to_string(OsStr::from_bytes(path.to_bytes()))?;
                let mut lines = content.lines();
                let name = CString::new(lines.next().unwrap_or_default())?;
                receiver
                    .begin_preset(Some(&name), None)?
                    .add_feature(c"Fixture");
                if let Some(id) = lines.next() {
                    receiver.add_plugin_id(UniversalPluginId::clap(&CString::new(id)?));
                }
            }
        }
        Ok(())
    }
}
