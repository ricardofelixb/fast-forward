use std::path::PathBuf;

use anyhow::Result;
use ff_engine::{Controller, Session, SessionHandle, audio::AudioOptions, ipc};

use super::shutdown_signals::ShutdownSignals;
use crate::output;

pub(super) fn run(
    file: Option<PathBuf>,
    audio: AudioOptions,
    no_midi: bool,
    start_controller: impl FnOnce(SessionHandle) -> Option<Controller>,
) -> Result<()> {
    let socket = ipc::socket_path()?;
    let server = ipc::Server::bind(&socket)?;
    let mut signals = ShutdownSignals::register()?;
    let session = Session::open_with_options(file, audio, no_midi)?;
    let controller = start_controller(session.clone());
    if let Some(controller) = &controller {
        output::controller::startup_hint(controller.initial_status())?;
    }
    let shutdown = server.shutdown_handle();
    signals.watch(
        move || shutdown.stop(),
        || output::listening(&socket).and_then(|()| server.run(&session)),
    )
}
