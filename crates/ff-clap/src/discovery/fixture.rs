//! In-process factory used by tests without loading native libraries.

mod echo;
mod events;
mod gate;
mod gui;
mod presets;
pub use echo::{FIXTURE_LIVE_ECHOES, fixture_edit_feedback};
pub use events::{HostEvent, fixture_socket};
pub use gate::{
    FIXTURE_CALLBACKS, FIXTURE_DEACTIVATIONS, FIXTURE_FAIL_LOAD, FIXTURE_FAIL_SAVE,
    FIXTURE_LATE_DIRTY, FIXTURE_LIVE_FRAMES, FIXTURE_LIVE_LOADS, FIXTURE_OFFSETS, FIXTURE_RESETS,
    FIXTURE_STALL_PROCESS, FIXTURE_STOPS, fixture_edit_gain, fixture_instances,
};

use std::{
    ffi::{CStr, CString},
    path::Path,
};

use clack_host::plugin::features::{AUDIO_EFFECT, INSTRUMENT};
use clack_plugin::entry::prelude::*;

pub(super) const SYSTEM_ROOT: &str = "FF_TEST_CLAP_SYSTEM_ROOT";

pub(super) fn load(path: &Path) -> Option<crate::Entry> {
    let file = path.file_name()?;
    if ![
        "fixture.clap",
        "fixture-live.clap",
        "fixture-events.clap",
        "fixture-gui.clap",
        "fixture-params.clap",
        "fixture-folder.clap",
    ]
    .iter()
    .any(|name| file == *name)
    {
        return None;
    }
    let path = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    crate::Entry::from_clack::<Fixture>(&path).ok()
}

struct Fixture(PluginFactoryWrapper<Factory>, Option<presets::Discovery>);

impl Entry for Fixture {
    fn new(path: Option<&CStr>) -> Result<Self, EntryLoadError> {
        if path.is_some_and(|path| path.to_bytes().ends_with(b"/fixture-folder.clap")) {
            let descriptors = vec![
                PluginDescriptor::new("ff.fixture.folder", "Fixture Folder Synth")
                    .with_features([INSTRUMENT]),
                PluginDescriptor::new("ff.effect.folder", "Fixture Folder Effect")
                    .with_features([AUDIO_EFFECT]),
            ];
            return Ok(Self(PluginFactoryWrapper::new(Factory(descriptors)), None));
        }
        let mut descriptors = vec![
            PluginDescriptor::new("ff.fixture", "Fixture Synth")
                .with_vendor("Fast Forward")
                .with_features([INSTRUMENT]),
            PluginDescriptor::new("ff.effect", "Fixture Effect").with_features([AUDIO_EFFECT]),
        ];
        if path.is_some_and(|path| path.to_bytes().ends_with(b"/fixture-live.clap")) {
            descriptors.extend([
                PluginDescriptor::new("ff.fixture.midi", "Fixture MIDI1 Synth")
                    .with_features([INSTRUMENT]),
                PluginDescriptor::new("ff.fixture.broken", "Fixture Broken Synth")
                    .with_features([INSTRUMENT]),
                PluginDescriptor::new("ff.effect.latency", "Fixture Delayed Effect")
                    .with_features([AUDIO_EFFECT]),
                PluginDescriptor::new("ff.effect.endless", "Fixture Endless Effect")
                    .with_features([AUDIO_EFFECT]),
                PluginDescriptor::new("ff.effect.mono", "Fixture Mono Effect")
                    .with_features([AUDIO_EFFECT]),
            ]);
        }
        if path.is_some_and(|path| path.to_bytes().ends_with(b"/fixture-events.clap")) {
            descriptors.push(
                PluginDescriptor::new("ff.fixture.events", "Fixture Events Synth")
                    .with_features([INSTRUMENT]),
            );
        }
        if path.is_some_and(|path| {
            let path = path.to_bytes();
            path.ends_with(b"/fixture-gui.clap") || path.ends_with(b"/fixture-live.clap")
        }) {
            descriptors.extend([
                PluginDescriptor::new("ff.fixture.gui", "Fixture GUI Synth")
                    .with_features([INSTRUMENT]),
                PluginDescriptor::new("ff.effect.gui", "Fixture GUI Effect")
                    .with_features([AUDIO_EFFECT]),
            ]);
        }
        if path.is_some_and(|path| path.to_bytes().ends_with(b"/fixture-params.clap")) {
            descriptors.extend([
                PluginDescriptor::new("ff.fixture.no-params", "Fixture without Params")
                    .with_features([INSTRUMENT]),
                PluginDescriptor::new("ff.fixture.read-only", "Fixture with Read-only Level")
                    .with_features([INSTRUMENT]),
                PluginDescriptor::new("ff.fixture.duplicate-names", "Fixture with Duplicate Names")
                    .with_features([INSTRUMENT]),
            ]);
        }
        let presets = path.is_some_and(|path| {
            let path = path.to_bytes();
            path.ends_with(b"/fixture.clap") || path.ends_with(b"/fixture-live.clap")
        });
        Ok(Self(
            PluginFactoryWrapper::new(Factory(descriptors)),
            presets.then(presets::factory),
        ))
    }

    fn declare_factories<'a>(&'a self, builder: &mut EntryFactories<'a>) {
        builder.register_factory(&self.0);
        if let Some(presets) = &self.1 {
            builder.register_factory(presets);
        }
    }
}

struct Factory(Vec<PluginDescriptor>);

impl PluginFactoryImpl for Factory {
    fn plugin_count(&self) -> u32 {
        u32::try_from(self.0.len()).expect("fixture descriptors fit in u32")
    }

    fn plugin_descriptor(&self, index: u32) -> Option<&PluginDescriptor> {
        self.0.get(index as usize)
    }

    fn create_plugin<'a>(&'a self, host: HostInfo<'a>, id: &CStr) -> Option<PluginInstance<'a>> {
        let descriptor = self
            .0
            .iter()
            .find(|descriptor| descriptor.id() == Some(id))?;
        let midi = match id.to_bytes() {
            b"ff.effect" | b"ff.effect.latency" | b"ff.effect.endless" | b"ff.effect.mono"
            | b"ff.effect.gui" | b"ff.effect.folder" => {
                return Some(echo::instance(host, descriptor, id));
            }
            b"ff.fixture"
            | b"ff.fixture.events"
            | b"ff.fixture.gui"
            | b"ff.fixture.folder"
            | b"ff.fixture.no-params"
            | b"ff.fixture.read-only"
            | b"ff.fixture.duplicate-names" => false,
            b"ff.fixture.midi" => true,
            _ => return None,
        };
        Some(gate::instance(host, descriptor, midi))
    }
}
