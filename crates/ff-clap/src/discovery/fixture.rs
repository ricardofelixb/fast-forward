//! In-process factory used by tests without loading native libraries.

mod gate;
pub use gate::{
    FIXTURE_CALLBACKS, FIXTURE_DEACTIVATIONS, FIXTURE_LIVE_FRAMES, FIXTURE_OFFSETS, FIXTURE_RESETS,
    FIXTURE_STOPS, fixture_instances,
};

use std::{
    ffi::{CStr, CString},
    path::Path,
};

use clack_host::plugin::features::{AUDIO_EFFECT, INSTRUMENT};
use clack_plugin::entry::prelude::*;

pub(super) const SYSTEM_ROOT: &str = "FF_TEST_CLAP_SYSTEM_ROOT";

pub(super) fn load(path: &Path) -> Option<crate::Entry> {
    if path.file_name()? != "fixture.clap" {
        return None;
    }
    let path = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    crate::Entry::from_clack::<Fixture>(&path).ok()
}

struct Fixture(PluginFactoryWrapper<Factory>);

impl Entry for Fixture {
    fn new(_: Option<&CStr>) -> Result<Self, EntryLoadError> {
        Ok(Self(PluginFactoryWrapper::new(Factory([
            PluginDescriptor::new("ff.fixture", "Fixture Synth")
                .with_vendor("Fast Forward")
                .with_features([INSTRUMENT]),
            PluginDescriptor::new("ff.effect", "Fixture Effect").with_features([AUDIO_EFFECT]),
        ]))))
    }

    fn declare_factories<'a>(&'a self, builder: &mut EntryFactories<'a>) {
        builder.register_factory(&self.0);
    }
}

struct Factory([PluginDescriptor; 2]);

impl PluginFactoryImpl for Factory {
    fn plugin_count(&self) -> u32 {
        2
    }

    fn plugin_descriptor(&self, index: u32) -> Option<&PluginDescriptor> {
        self.0.get(index as usize)
    }

    fn create_plugin<'a>(&'a self, host: HostInfo<'a>, id: &CStr) -> Option<PluginInstance<'a>> {
        (self.0[0].id() == Some(id)).then(|| gate::instance(host, &self.0[0]))
    }
}
