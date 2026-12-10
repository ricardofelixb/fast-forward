use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread::{self, ThreadId};

use clack_extensions::thread_check::{HostThreadCheck, HostThreadCheckImpl};
use clack_host::prelude::*;

use crate::{ClapError as Error, Instance, owner::Message};

thread_local! { static AUDIO_OWNER: Cell<bool> = const { Cell::new(false) }; }

// A render worker is the symbolic audio owner only while calling the plugin.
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

pub(crate) struct Shared {
    main_owner: ThreadId,
    callback_pending: AtomicBool,
    wake: Option<(u64, mpsc::Sender<Message>)>,
}

impl Shared {
    pub(crate) fn new(wake: Option<(u64, mpsc::Sender<Message>)>) -> Self {
        Self {
            main_owner: thread::current().id(),
            callback_pending: AtomicBool::new(false),
            wake,
        }
    }
}

impl SharedHandler<'_> for Shared {
    // Offline rendering owns the block clock; restart is not supported.
    fn request_restart(&self) {}
    fn request_process(&self) {}

    fn request_callback(&self) {
        if !self.callback_pending.swap(true, Ordering::AcqRel)
            && let Some((token, owner)) = &self.wake
        {
            let _sent = owner.send(Message::Callback(*token));
        }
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

impl HostHandlers for Host {
    type Shared<'a> = Shared;
    type MainThread<'a> = ();
    type AudioProcessor<'a> = ();

    fn declare_extensions(builder: &mut HostExtensions<'_, Self>, _: &Shared) {
        builder.register::<HostThreadCheck>();
    }
}

impl Instance {
    pub(crate) fn dispatch_callback(&mut self) {
        // A new request made during the callback stays pending for the next turn.
        if self
            .0
            .access_shared_handler(|shared| shared.callback_pending.swap(false, Ordering::AcqRel))
        {
            self.0.call_on_main_thread_callback();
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
        let activated = self.0.activate(|_, ()| (), config);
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
