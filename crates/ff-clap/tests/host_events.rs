//! Exercise the installed owner's CLAP timer and POSIX fd ABI without an audio clock.
#![forbid(unsafe_code)]

use std::{
    env, fs,
    io::Write,
    os::{fd::AsRawFd, unix::net::UnixStream},
    process,
    sync::{atomic::Ordering, mpsc},
    thread,
    time::{Duration, Instant},
};

use ff_clap::{
    BlockTime, FIXTURE_CALLBACKS, FIXTURE_DEACTIVATIONS, FIXTURE_LIVE_FRAMES, HostEvent,
    fixture_socket, prepare_live_instrument,
};

const LIMIT: Duration = Duration::from_secs(2);

fn in_fixture(test: &str) -> bool {
    const ROOT: &str = "FF_TEST_CLAP_SYSTEM_ROOT";
    if env::var_os(ROOT).is_some() {
        return true;
    }
    let plugins = tempfile::tempdir().expect("temporary catalog");
    fs::write(plugins.path().join("fixture-events.clap"), b"").expect("fixture entry");
    let child = process::Command::new(env::current_exe().expect("test executable"))
        .args(["--exact", test])
        .env(ROOT, plugins.path())
        .output()
        .expect("isolated owner process");
    assert!(
        child.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    false
}

fn next(events: &mpsc::Receiver<HostEvent>, deadline: Instant) -> HostEvent {
    events
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .expect("owner delivered the event before deadline")
}

#[test]
fn socket_and_timers_run_without_audio_or_frames() {
    if !in_fixture("socket_and_timers_run_without_audio_or_frames") {
        return;
    }
    let (socket, mut peer) = UnixStream::pair().unwrap();
    let events = fixture_socket(socket, false);
    let instrument = prepare_live_instrument("ff.fixture.events", 48_000, 0, None)
        .expect("the installed host exposes timer and fd support at init");
    let deadline = Instant::now() + LIMIT;
    let HostEvent::Init(owner) = next(&events, deadline) else {
        panic!("missing initialization")
    };
    assert_ne!(owner, thread::current().id());
    peer.write_all(&[12, 34]).unwrap();
    let mut ticks = 0;
    let mut reads = Vec::new();
    loop {
        match next(&events, deadline) {
            HostEvent::Tick => ticks += 1,
            HostEvent::Read(byte) => reads.push(byte),
            HostEvent::Write => break,
            other => panic!("unexpected event: {other:?}"),
        }
    }
    assert_eq!(ticks, 2);
    assert_eq!(reads, [12, 34]);
    drop(peer);
    assert!(matches!(next(&events, deadline), HostEvent::Error));
    let expected = [&[0, 255, 128, 34][..], &1.0_f64.to_le_bytes()].concat();
    assert_eq!(
        instrument
            .state_handle()
            .snapshot()
            .unwrap()
            .bytes
            .as_deref(),
        Some(expected.as_slice())
    );
    assert!(
        events.recv_timeout(Duration::from_millis(70)).is_err(),
        "self-unregistered sources cannot fire again"
    );
}

#[test]
fn audio_requests_restart_safely_and_retired_socket_can_be_reregistered() {
    if !in_fixture("audio_requests_restart_safely_and_retired_socket_can_be_reregistered") {
        return;
    }
    let (socket, mut peer) = UnixStream::pair().unwrap();
    let raw = socket.as_raw_fd();
    let retired = fixture_socket(socket, true);
    let mut first = prepare_live_instrument("ff.fixture.events", 48_000, 0, None).unwrap();
    let deadline = Instant::now() + LIMIT;
    assert!(matches!(next(&retired, deadline), HostEvent::Init(_)));
    peer.write_all(&[21, 42]).unwrap();
    while !matches!(next(&retired, deadline), HostEvent::Read(21)) {}

    let state = first.state_handle();
    let mut frame = 0;
    let mut process = || {
        first
            .process_live(
                BlockTime {
                    frame,
                    beat: 0.0,
                    tempo: 120.0,
                    playing: false,
                },
                0,
                1,
                &[],
                false,
            )
            .expect("a restart does not permanently fail the instrument");
        frame += 1;
    };
    process(); // first audio-role call requests callback, process and restart
    while FIXTURE_CALLBACKS.load(Ordering::Relaxed) == 0 || !state.process_requested() {
        assert!(
            Instant::now() < deadline,
            "audio callback request must reach idle owner"
        );
        thread::sleep(Duration::from_millis(1));
    }
    while FIXTURE_DEACTIVATIONS.load(Ordering::Relaxed) == 0 {
        assert!(
            Instant::now() < deadline,
            "restart must stop processing then deactivate on the owner"
        );
        process();
        thread::sleep(Duration::from_millis(1));
    }
    let processed = FIXTURE_LIVE_FRAMES.load(Ordering::Relaxed);
    while FIXTURE_LIVE_FRAMES.load(Ordering::Relaxed) == processed {
        assert!(
            Instant::now() < deadline,
            "the same instrument resumes processing"
        );
        process();
        thread::sleep(Duration::from_millis(1));
    }

    assert!(
        !state.process_requested(),
        "the resumed audio block services the process request"
    );

    // Retire with pending input and live registrations, then present the exact
    // same open descriptor to a new instance; no owner may close it or keep it registered.
    let dropped = thread::spawn(move || drop(first));
    let socket = loop {
        if let HostEvent::Retired(socket) = next(&retired, deadline) {
            break socket;
        }
    };
    assert_eq!(raw, socket.as_raw_fd());
    assert!(matches!(
        retired.recv_timeout(LIMIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    let replacement = fixture_socket(socket, false);
    let second = prepare_live_instrument("ff.fixture.events", 48_000, 0, None).unwrap();
    assert!(matches!(next(&replacement, deadline), HostEvent::Init(_)));
    while !matches!(next(&replacement, deadline), HostEvent::Read(42)) {}
    let (done, finished) = mpsc::channel();
    thread::spawn(move || {
        drop(second);
        dropped.join().expect("retirement completed");
        ff_clap::shutdown();
        done.send(()).expect("test is waiting for shutdown");
    });
    finished
        .recv_timeout(LIMIT)
        .expect("command waker shuts down idle owner");
}
