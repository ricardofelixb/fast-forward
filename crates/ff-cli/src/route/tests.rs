use std::{
    env,
    os::unix::net::UnixDatagram,
    process::Command,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use ff_kontrol::{host_mode, midi_mode, models::Model};

use super::{AudioOptions, Controller, serve};

#[test]
fn serve_restores_keyboard_on_shutdown_signals() -> Result<()> {
    assert_restores_keyboard(
        "route::tests::serve_restores_keyboard_on_shutdown_signals",
        |device| {
            serve::run(
                None,
                AudioOptions::from_preference(None, true),
                true,
                |session| Some(Controller::start_with_device(session, Model::M32, device)),
            )
        },
    )
}

#[cfg(feature = "ui")]
#[test]
fn window_restores_keyboard_on_shutdown_signals() -> Result<()> {
    assert_restores_keyboard(
        "route::tests::window_restores_keyboard_on_shutdown_signals",
        |device| {
            let (repaint, wake) = std::sync::mpsc::channel();
            super::run_window(
                None,
                AudioOptions::from_preference(None, true),
                true,
                |session| {
                    let edit = ff_core::Command::TrackAdd {
                        name: Some("unsaved".into()),
                        patch: None,
                        audio: false,
                        position: None,
                    };
                    session
                        .execute(edit.into())
                        .result
                        .expect("make the project dirty");
                    session.subscribe(move |_| {
                        let _sent = repaint.send(());
                    });
                    Some(Controller::start_with_device(session, Model::M32, device))
                },
                |session, _| {
                    // Like the native window, wake on session updates and close on quit.
                    while !session.is_quitting() {
                        wake.recv()?;
                    }
                    Ok(())
                },
            )
        },
    )
}

fn assert_restores_keyboard(
    test: &str,
    run: impl FnOnce(UnixDatagram) -> Result<()>,
) -> Result<()> {
    const PEER: &str = "FF_SHUTDOWN_TEST_PEER";
    const TIMEOUT: Duration = Duration::from_secs(5);
    if let Some(peer) = env::var_os(PEER) {
        let device = UnixDatagram::unbound()?;
        device.connect(peer)?;
        return run(device);
    }

    for signal in ["INT", "TERM"] {
        let root = tempfile::tempdir()?;
        let address = root.path().join("hid");
        let peer = UnixDatagram::bind(&address)?;
        peer.set_read_timeout(Some(TIMEOUT))?;
        let mut child = Command::new(env::current_exe()?)
            .args(["--exact", test])
            .env(PEER, &address)
            .env("XDG_RUNTIME_DIR", root.path())
            .spawn()?;

        // Once the keyboard is in host mode, even a signal during startup must restore it.
        let mut report = [0; 1024];
        let entered_host = peer
            .recv(&mut report)
            .map(|len| report[..len] == host_mode());
        let sent = Command::new("kill")
            .arg(format!("-{signal}"))
            .arg(child.id().to_string())
            .status();
        let deadline = Instant::now() + TIMEOUT;
        let exited = loop {
            let status = child.try_wait()?;
            if status.is_some() || Instant::now() >= deadline {
                break status;
            }
            thread::sleep(Duration::from_millis(10));
        };
        if exited.is_none() {
            child.kill()?;
            child.wait()?;
        }

        ensure!(entered_host?, "{test} must put the device in host mode");
        ensure!(sent?.success(), "send SIG{signal}");
        let status = exited.context("the child must stop after the signal")?;
        peer.set_nonblocking(true)?;
        ensure!(
            std::iter::from_fn(|| peer
                .recv(&mut report)
                .ok()
                .map(|len| report[..len] == midi_mode()))
            .any(|restored| restored),
            "{test} did not restore MIDI mode on SIG{signal}: {status}"
        );
        ensure!(status.success(), "{test} did not exit cleanly: {status}");
        ensure!(
            !root.path().join("fast-forward/ff.sock").exists(),
            "{test} left the IPC socket behind"
        );
    }
    Ok(())
}
