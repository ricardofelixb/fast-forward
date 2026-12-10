use std::{
    env,
    os::unix::net::UnixDatagram,
    process::Command,
    thread,
    time::{Duration, Instant},
};

use ff_kontrol::{host_mode, midi_mode, models::Model};

use super::{AudioOptions, Controller, run};

#[test]
fn serve_restores_keyboard_on_shutdown_signals() {
    const PEER: &str = "FF_SERVE_TEST_PEER";
    const TIMEOUT: Duration = Duration::from_secs(5);
    if let Some(peer) = env::var_os(PEER) {
        let device = UnixDatagram::unbound().unwrap();
        device.connect(peer).unwrap();
        run(
            None,
            AudioOptions::from_preference(None, true),
            true,
            |session| Some(Controller::start_with_device(session, Model::M32, device)),
        )
        .unwrap();
        return;
    }

    for signal in ["INT", "TERM"] {
        let root = tempfile::tempdir().unwrap();
        let address = root.path().join("hid");
        let peer = UnixDatagram::bind(&address).unwrap();
        peer.set_read_timeout(Some(TIMEOUT)).unwrap();
        let mut child = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "route::serve::tests::serve_restores_keyboard_on_shutdown_signals",
            ])
            .env(PEER, &address)
            .env("XDG_RUNTIME_DIR", root.path())
            .spawn()
            .unwrap();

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
            let status = child.try_wait().unwrap();
            if status.is_some() || Instant::now() >= deadline {
                break status;
            }
            thread::sleep(Duration::from_millis(10));
        };
        if exited.is_none() {
            child.kill().unwrap();
            child.wait().unwrap();
        }

        assert!(
            entered_host.unwrap(),
            "serve must put the device in host mode"
        );
        assert!(sent.unwrap().success(), "send SIG{signal}");
        let status = exited.expect("serve must stop after the signal");
        peer.set_nonblocking(true).unwrap();
        assert!(
            std::iter::from_fn(|| peer
                .recv(&mut report)
                .ok()
                .map(|len| report[..len] == midi_mode()))
            .any(|restored| restored),
            "serve did not restore MIDI mode on SIG{signal}: {status}"
        );
        assert!(status.success(), "serve did not exit cleanly: {status}");
        assert!(!root.path().join("fast-forward/ff.sock").exists());
    }
}
