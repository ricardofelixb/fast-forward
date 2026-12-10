//! Exercise the installed owner's CLAP timer and POSIX fd ABI without an audio clock.
#![forbid(unsafe_code)]

use std::{
    env, fs,
    io::Write,
    os::unix::net::UnixStream,
    process, thread,
    time::{Duration, Instant},
};

use ff_clap::{HostEvent, fixture_socket, prepare_live_instrument};

#[test]
fn socket_and_timers_run_without_audio_or_frames() {
    const ROOT: &str = "FF_TEST_CLAP_SYSTEM_ROOT";
    if env::var_os(ROOT).is_none() {
        let plugins = tempfile::tempdir().unwrap();
        fs::write(plugins.path().join("fixture-events.clap"), b"").unwrap();
        let child = process::Command::new(env::current_exe().unwrap())
            .args(["--exact", "socket_and_timers_run_without_audio_or_frames"])
            .env(ROOT, plugins.path())
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );
        return;
    }
    let (socket, mut peer) = UnixStream::pair().unwrap();
    let events = fixture_socket(socket);
    let instrument = prepare_live_instrument("ff.fixture.events", 48_000, 0, None)
        .expect("the installed host exposes timer and fd support at init");
    let deadline = Instant::now() + Duration::from_secs(2);
    let next = || {
        events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("owner delivered the event before deadline")
    };
    let HostEvent::Init(owner) = next() else {
        panic!("missing initialization")
    };
    assert_ne!(owner, thread::current().id());
    peer.write_all(&[12, 34]).unwrap();
    let mut ticks = 0;
    let mut reads = Vec::new();
    loop {
        match next() {
            HostEvent::Tick => ticks += 1,
            HostEvent::Read(byte) => reads.push(byte),
            HostEvent::Write => break,
            HostEvent::Init(_) => panic!("unexpected initialization"),
        }
    }
    assert_eq!(ticks, 2);
    assert_eq!(reads, [12, 34]);
    assert_eq!(
        instrument
            .state_handle()
            .snapshot()
            .unwrap()
            .bytes
            .as_deref(),
        Some([0, 255, 128, 34].as_slice())
    );
    assert!(
        events.recv_timeout(Duration::from_millis(70)).is_err(),
        "self-unregistered sources cannot fire again"
    );
}
