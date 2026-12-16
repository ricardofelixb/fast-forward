//! Hosting for trusted, in-process Linux CLAP instruments and effects.
//!
//! Open entries and use their instances on the host's designated main thread.
//! Entry and instance handles cannot be sent to another thread.
#![deny(unsafe_code)]

mod discovery;
mod effect;
mod host;
mod instrument;
mod offline;
mod owner;
mod params;
mod presets;

use std::ffi::CStr;
use std::fmt;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use clack_host::entry::{PluginEntry, PluginEntryError};
use clack_host::prelude::{HostInfo, PluginInstance, PluginInstanceError};

#[cfg(feature = "test-synth")]
pub use discovery::fixture::{
    FIXTURE_CALLBACKS, FIXTURE_DEACTIVATIONS, FIXTURE_FAIL_LOAD, FIXTURE_FAIL_SAVE,
    FIXTURE_LATE_DIRTY, FIXTURE_LIVE_ECHOES, FIXTURE_LIVE_FRAMES, FIXTURE_LIVE_LOADS,
    FIXTURE_OFFSETS, FIXTURE_RESETS, FIXTURE_STALL_PROCESS, FIXTURE_STOPS, HostEvent,
    fixture_edit_feedback, fixture_edit_gain, fixture_instances, fixture_socket,
};
pub use discovery::{Catalog, Descriptor};
pub use effect::{OfflineEffect, prepare_effect, prepare_live_effect};
use host::Host;
pub use instrument::Note;
pub use offline::{BLOCK_FRAMES, BlockTime, NoteEdge, OfflineInstrument};
pub use owner::editor::EditorError;
#[cfg(feature = "test-synth")]
#[doc(hidden)]
pub use owner::editor::fixture as test_editor;
pub use owner::{
    describe_state, edit_state, installed_instruments, installed_plugins, prepare_instrument,
    prepare_instrument_with_state, prepare_live_instrument, require_preset_load, shutdown,
};
pub use params::{
    AUTOMATION_EVENTS, Edit, Edited, LiveEdit, Param, ParamEdge, ParamFlags, ParamLookup,
    ParamValue, find_param,
};
pub use presets::{
    Preset, PresetIndex, PresetLocation, PresetSource, PresetStatus, invalidate_preset_index,
    preset_index,
};
pub use state::{StateHandle, StateSnapshot};
mod state;

/// A loaded CLAP entry owned by the host's main thread.
pub struct Entry(PluginEntry, PathBuf, PhantomData<Rc<()>>);

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entry").finish_non_exhaustive()
    }
}

impl Entry {
    /// Loads a trusted native CLAP library on the calling main thread.
    ///
    /// Only pass paths selected from a trusted source. Loading executes native
    /// code in this process; an invalid or misbehaving plugin can crash or hang it.
    ///
    /// # Errors
    /// Returns an error if Clack fails to load or initialize the entry.
    #[expect(
        unsafe_code,
        reason = "native CLAP library loading requires Clack's unsafe API"
    )]
    pub fn load_trusted(path: &Path) -> Result<Self, ClapError> {
        // SAFETY: This is the trusted-library boundary. The caller selects a
        // library trusted to supply a valid CLAP entry and obey its ABI. Clack
        // owns the library and keeps it loaded for the lifetime of its instances.
        let entry = unsafe { PluginEntry::load(path) }?;
        Ok(Self(entry, path.to_owned(), PhantomData))
    }

    /// Loads an in-process Clack fixture on the calling main thread.
    ///
    /// # Errors
    /// Returns an error if the fixture entry fails to initialize.
    #[cfg(feature = "test-synth")]
    pub fn from_clack<E: clack_plugin::entry::Entry>(path: &CStr) -> Result<Self, ClapError> {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        Ok(Self(
            PluginEntry::load_from_clack::<E>(path)?,
            PathBuf::from(OsStr::from_bytes(path.to_bytes())),
            PhantomData,
        ))
    }

    fn descriptors(&self) -> Vec<Descriptor> {
        let Some(factory) = self.0.get_plugin_factory() else {
            return Vec::new();
        };
        factory
            .plugin_descriptors()
            .filter_map(|descriptor| {
                let id = descriptor.id()?.to_str().ok()?.to_owned();
                let name = descriptor.name()?.to_string_lossy().into_owned();
                let vendor = descriptor
                    .vendor()
                    .unwrap_or(c"")
                    .to_string_lossy()
                    .into_owned();
                let features = descriptor
                    .features()
                    .map(|feature| feature.to_string_lossy().into_owned())
                    .collect();
                Some(Descriptor {
                    id,
                    name,
                    vendor,
                    features,
                })
            })
            .collect()
    }

    /// Selects a descriptor by CLAP ID and creates and initializes an instance.
    ///
    /// # Errors
    /// Returns an error if the factory or descriptor is missing or creation fails.
    pub fn instantiate(&self, id: &CStr) -> Result<Instance, ClapError> {
        self.instantiate_with_events(id, None)
    }

    fn instantiate_with_events(
        &self,
        id: &CStr,
        events: Option<owner::Scope>,
    ) -> Result<Instance, ClapError> {
        let factory = self
            .0
            .get_plugin_factory()
            .ok_or(PluginInstanceError::MissingPluginFactory)?;
        if !factory
            .plugin_descriptors()
            .any(|descriptor| descriptor.id() == Some(id))
        {
            return Err(ClapError::MissingDescriptor(
                id.to_string_lossy().into_owned(),
            ));
        }
        let info = host_info();
        let owner_events = events.is_some();
        let mut instance = Instance(PluginInstance::<Host>::new(
            |()| host::Shared::new(owner_events),
            |shared| host::Main {
                signals: &shared.signals,
                events,
                preset: host::PresetCallbacks::default(),
            },
            &self.0,
            id,
            &info,
        )?);
        instance.dispatch_callback();
        Ok(instance)
    }
}

fn host_info() -> HostInfo {
    HostInfo::new(
        "Fast Forward",
        "Fast Forward",
        "",
        env!("CARGO_PKG_VERSION"),
    )
    .expect("host metadata has no NUL bytes")
}

/// An initialized CLAP instance owned by the host's main thread.
pub struct Instance(PluginInstance<Host>);

impl fmt::Debug for Instance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Instance").finish_non_exhaustive()
    }
}

/// A loading, lifecycle, or rendering failure.
#[derive(Debug, thiserror::Error)]
pub enum ClapError {
    /// The CLAP entry could not be loaded or initialized.
    #[error("could not load CLAP entry: {0}")]
    Entry(#[from] PluginEntryError),
    /// The factory does not advertise the requested ID.
    #[error("no CLAP descriptor with ID {0}")]
    MissingDescriptor(String),
    /// The plugin instance failed a lifecycle or processing call.
    #[error("CLAP instance: {0}")]
    Instance(#[from] PluginInstanceError),
    /// The plugin does not have the supported audio layout.
    #[error("CLAP instrument requires no audio inputs and one main stereo output")]
    AudioLayout,
    /// The effect does not have the supported main audio port layout.
    #[error("CLAP effect requires one main stereo input and one main stereo output")]
    EffectLayout,
    /// The plugin does not have a supported note input.
    #[error("CLAP instrument requires one CLAP or MIDI 1 note input")]
    NoteLayout,
    /// The render rate, frame count, note, or timing is invalid.
    #[error("invalid CLAP note render settings")]
    RenderSettings,
    /// Offline rendering cannot honor a hard realtime requirement.
    #[error("CLAP instrument requires realtime processing")]
    RealtimeOnly,
    /// The plugin refused to switch offline before activation.
    #[error("CLAP instrument rejected offline rendering")]
    OfflineMode(#[source] clack_extensions::render::PluginRenderError),
    /// The plugin could not restore the saved bytes.
    #[error("could not restore CLAP state: {0}")]
    StateLoad(&'static str),
    /// The plugin could not produce a complete state stream.
    #[error("could not save CLAP state: {0}")]
    StateSave(&'static str),
    /// The plugin does not expose `clap.params`.
    #[error("plugin has no CLAP parameters extension")]
    NoParams,
    /// No parameter has this ID.
    #[error("unknown CLAP parameter ID {0}")]
    UnknownParam(u32),
    /// A selector did not resolve to one parameter.
    #[error(transparent)]
    ParamLookup(#[from] ParamLookup),
    /// The requested value is outside the parameter's range.
    #[error("CLAP parameter value must be between {min} and {max}")]
    ParamRange {
        /// Minimum plain value.
        min: f64,
        /// Maximum plain value.
        max: f64,
    },
    /// The plugin could not convert the supplied text into a value.
    #[error("CLAP plugin refused the parameter text")]
    ParamText,
    /// The host cannot change this parameter.
    #[error("CLAP parameter {0} is read-only")]
    ReadOnly(u32),
    /// The main-thread owner is unavailable.
    #[error("CLAP owner: {0}")]
    Owner(#[source] std::io::Error),
    /// The preset worker could not start or reopen the selected entry.
    #[error("CLAP preset index: {0}")]
    PresetIndex(#[source] std::io::Error),
    /// The plugin does not expose `clap.preset-load`.
    #[error("plugin has no CLAP preset load extension")]
    NoPresetLoad,
    /// The preset could not be loaded.
    #[error("{0}")]
    PresetLoadFailed(String),
    /// Presets must be loaded through a headless state edit.
    #[error("cannot load a preset through the live parameter API")]
    PresetRequiresInactive,
    /// The audio owner could not be started.
    #[error("could not spawn CLAP audio thread: {0}")]
    AudioThread(#[from] std::io::Error),
    /// The audio owner panicked while running the block.
    #[error("CLAP audio thread panicked")]
    AudioThreadPanicked,
}
