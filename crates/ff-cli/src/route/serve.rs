use std::{path::PathBuf, thread};

use anyhow::{Context, Result};
use async_signal::{Signal, Signals};
use ff_engine::{Controller, Session, SessionHandle, audio::AudioOptions, ipc};
use futures_lite::{StreamExt, future};

use crate::output;

#[cfg(test)]
mod tests;

pub(super) fn run(
    file: Option<PathBuf>,
    audio: AudioOptions,
    no_midi: bool,
    start_controller: impl FnOnce(SessionHandle) -> Option<Controller>,
) -> Result<()> {
    let socket = ipc::socket_path()?;
    let server = ipc::Server::bind(&socket)?;
    // Catch signals before the keyboard enters host mode and until it has been restored.
    let mut signals =
        Signals::new([Signal::Int, Signal::Term]).context("register serve shutdown signals")?;
    let session = Session::open_with_options(file, audio, no_midi)?;
    let controller = start_controller(session.clone());
    if let Some(controller) = &controller {
        output::controller::startup_hint(controller.initial_status())?;
    }
    let shutdown = server.shutdown_handle();
    thread::scope(|scope| {
        let (done, finished) = async_channel::bounded::<()>(1);
        let signals = &mut signals;
        let watcher = thread::Builder::new()
            .name("ff-serve-signals".into())
            .spawn_scoped(scope, move || {
                future::block_on(future::race(
                    async {
                        let signal = signals.next().await;
                        shutdown.stop();
                        signal
                            .transpose()
                            .map(|_| ())
                            .context("read serve shutdown signal")
                    },
                    async {
                        // IPC quit and startup errors also need to release the watcher.
                        let _ = finished.recv().await;
                        Ok(())
                    },
                ))
            })
            .context("start serve signal watcher")?;
        let result = output::listening(&socket).and_then(|()| server.run(&session));
        drop(done);
        let watched = watcher.join().expect("serve signal watcher does not panic");
        result.and(watched)
    })
}
