use std::cell::Cell;
use std::ffi::CStr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{
    Arc,
    atomic::{AtomicU8, AtomicU64, Ordering},
};
use std::thread::{self, ThreadId};

use clack_extensions::{
    gui::HostGui,
    log::{HostLog, HostLogImpl, LogSeverity},
    params::{
        HostParams, HostParamsImplMainThread, HostParamsImplShared, ParamClearFlags,
        ParamRescanFlags, PluginParams,
    },
    posix_fd::HostPosixFd,
    preset_discovery::{HostPresetLoad, HostPresetLoadImpl, preset_data::Location},
    state::{HostState, HostStateImpl},
    thread_check::{HostThreadCheck, HostThreadCheckImpl},
    timer::HostTimer,
};
use clack_host::events::{
    event_types::ParamValueEvent,
    io::{OutputEventBuffer, TryPushError},
};
use clack_host::prelude::*;

use crate::{
    ClapError as Error, Instance,
    owner::{Scope, editor::GuiRequests},
};

thread_local! { static AUDIO_OWNER: Cell<bool> = const { Cell::new(false) }; }

// The calling thread is the symbolic audio owner only during an audio-role call.
// For an offline instance that thread is also its CLAP main thread.
pub(crate) fn audio_call<T>(call: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            AUDIO_OWNER.set(self.0);
        }
    }
    let _restore = Restore(AUDIO_OWNER.replace(true));
    call()
}

pub(crate) struct Host;

const CALLBACK: u8 = 1;
pub(crate) const RESTART: u8 = 2;
pub(crate) const PROCESS: u8 = 4;

pub(crate) struct Shared {
    main_owner: ThreadId,
    main_requests: AtomicU8,
    owner_events: bool,
    pub(crate) gui: GuiRequests,
    pub(crate) signals: Arc<Signals>,
}

impl Shared {
    pub(crate) fn new(owner_events: bool) -> Self {
        Self {
            main_owner: thread::current().id(),
            main_requests: AtomicU8::new(0),
            owner_events,
            gui: GuiRequests::default(),
            signals: Arc::default(),
        }
    }
}

impl SharedHandler<'_> for Shared {
    fn request_restart(&self) {
        self.main_requests.fetch_or(RESTART, Ordering::Release);
    }

    fn request_process(&self) {
        self.main_requests.fetch_or(PROCESS, Ordering::Release);
    }

    fn request_callback(&self) {
        self.main_requests.fetch_or(CALLBACK, Ordering::Release);
    }
}

impl HostLogImpl for Shared {
    fn log(&self, _: LogSeverity, _: &str) {
        // Do not let plugin diagnostics prepend text to the CLI's structured replies.
    }
}

impl HostThreadCheckImpl for Shared {
    fn is_main_thread(&self) -> bool {
        self.main_owner == thread::current().id()
    }

    fn is_audio_thread(&self) -> bool {
        AUDIO_OWNER.get()
    }
}

#[derive(Debug, Default)]
pub(crate) struct Signals {
    pub(crate) processing_requests: AtomicU8,
    pub(crate) generation: AtomicU64,
    pub(crate) state_loads: AtomicU64,
    pub(crate) requested: AtomicU64,
    pub(crate) flushed: AtomicU64,
    // Queue positions are one-based. Audio publishes the drain position after
    // process returns; the owner can invalidate entries still waiting in the ring.
    pub(crate) params_drained: AtomicU64,
    pub(crate) params_failed: AtomicU64,
    pub(crate) params_superseded: AtomicU64,
}

impl Signals {
    fn dirty(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    pub(crate) fn pending_flush(&self) -> Option<u64> {
        let requested = self.requested.load(Ordering::Acquire);
        (requested != self.flushed.load(Ordering::Acquire)).then_some(requested)
    }

    pub(crate) fn complete_flush(&self, request: u64) {
        self.dirty();
        self.flushed.store(request, Ordering::Release);
    }
}

pub(crate) struct ParamOutput<'a>(pub(crate) &'a Signals);

impl OutputEventBuffer for ParamOutput<'_> {
    fn try_push(&mut self, event: &UnknownEvent) -> Result<(), TryPushError> {
        if event.as_event::<ParamValueEvent>().is_some() {
            self.0.dirty();
        }
        Ok(())
    }
}

impl HostParamsImplShared for Shared {
    fn request_flush(&self) {
        self.signals.requested.fetch_add(1, Ordering::Release);
        self.signals.dirty();
    }
}

pub(crate) struct Main<'a> {
    pub(crate) signals: &'a Signals,
    pub(crate) events: Option<Scope>,
    pub(crate) preset: PresetCallbacks,
}

#[derive(Default)]
pub(crate) struct PresetCallbacks {
    pub(crate) error: Cell<Option<String>>,
    pub(crate) loaded: Cell<bool>,
}

impl<'a> MainThreadHandler<'a> for Main<'a> {}

impl HostPresetLoadImpl for Main<'_> {
    fn on_error(&self, _: Location<'_>, _: Option<&CStr>, _: i32, message: Option<&CStr>) {
        if let Some(message) = message {
            self.preset
                .error
                .set(Some(message.to_string_lossy().into_owned()));
        }
    }

    fn loaded(&self, _: Location<'_>, _: Option<&CStr>) {
        self.preset.loaded.set(true);
    }
}

impl HostStateImpl for Main<'_> {
    fn mark_dirty(&self) {
        self.signals.dirty();
    }
}

impl HostParamsImplMainThread for Main<'_> {
    fn rescan(&self, flags: ParamRescanFlags) {
        if flags.intersects(ParamRescanFlags::VALUES | ParamRescanFlags::ALL) {
            self.signals.dirty();
        }
    }

    fn clear(&self, _: ClapId, _: ParamClearFlags) {}
}

impl HostHandlers for Host {
    type Shared<'a> = Shared;
    type MainThread<'a> = Main<'a>;
    type AudioProcessor<'a> = ();

    fn declare_extensions(builder: &mut HostExtensions<'_, Self>, shared: &Shared) {
        builder
            .register::<HostThreadCheck>()
            .register::<HostLog>()
            .register::<HostState>()
            .register::<HostParams>()
            .register::<HostPresetLoad>();
        if shared.owner_events {
            builder
                .register::<HostTimer>()
                .register::<HostPosixFd>()
                .register::<HostGui>();
        }
    }
}

impl Instance {
    pub(crate) fn signals(&self) -> Arc<Signals> {
        self.0
            .access_shared_handler(|shared| Arc::clone(&shared.signals))
    }

    pub(crate) fn dispatch_callback(&mut self) {
        // A new request made during the callback stays pending for the next turn.
        let requests = self.0.access_shared_handler(|shared| {
            let requests = shared.main_requests.swap(0, Ordering::AcqRel);
            let processing = requests & (RESTART | PROCESS);
            if shared.owner_events && processing != 0 {
                shared
                    .signals
                    .processing_requests
                    .fetch_or(processing, Ordering::Release);
            }
            requests
        });
        if requests & CALLBACK != 0 {
            self.0.call_on_main_thread_callback();
        }
        let signals = self.signals();
        if let Some(request) = signals.pending_flush()
            && let Some(mut handle) = self.0.inactive_plugin_handle()
        {
            if let Some(params) = handle.get_extension::<PluginParams>() {
                params.flush(
                    &mut handle,
                    &InputEvents::empty(),
                    &mut OutputEvents::from_buffer(&mut ParamOutput(&signals)),
                );
            }
            signals.complete_flush(request);
        }
    }

    // Keep activation and deactivation on the main owner even when the audio
    // owner fails to spawn or the plugin refuses to start or process.
    pub(crate) fn with_audio(
        &mut self,
        config: PluginAudioConfiguration,
        process: impl FnOnce(&mut StartedPluginAudioProcessor<Host>) -> Result<(), PluginInstanceError>
        + Send,
    ) -> Result<(), Error> {
        let activated = self.0.activate(|_, _| (), config);
        self.dispatch_callback();
        let stopped = activated?;
        let joined = thread::scope(|scope| {
            thread::Builder::new()
                .spawn_scoped(scope, move || {
                    AUDIO_OWNER.set(true);
                    let mut started = match stopped.start_processing() {
                        Ok(started) => started,
                        Err(error) => {
                            return (
                                error.into_stopped_processor(),
                                Err(PluginInstanceError::StartProcessingFailed.into()),
                            );
                        }
                    };
                    // Stop on this worker even if the host's process closure unwinds.
                    let result = catch_unwind(AssertUnwindSafe(|| process(&mut started)))
                        .map_err(|_panic| Error::AudioThreadPanicked)
                        .and_then(|result| result.map_err(Error::from));
                    (started.stop_processing(), result)
                })?
                .join()
                .map_err(|_panic| Error::AudioThreadPanicked)
        });
        self.dispatch_callback();
        let result = match joined {
            Ok((stopped, result)) => {
                self.0.deactivate(stopped);
                result
            }
            Err(error) => {
                // The thread closure was dropped; its processor handle is gone.
                self.0.try_deactivate()?;
                Err(error)
            }
        };
        self.dispatch_callback();
        result
    }
}
