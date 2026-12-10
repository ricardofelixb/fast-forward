//! Exercise the installed owner's CLAP timer and POSIX fd ABI without an audio clock.
#![forbid(unsafe_code)]

use std::{
    io::Write,
    os::{fd::AsRawFd, unix::net::UnixStream},
    sync::{atomic::Ordering, mpsc},
    thread,
    time::{Duration, Instant},
};

use ff_clap::{
    BlockTime, FIXTURE_CALLBACKS, FIXTURE_DEACTIVATIONS, FIXTURE_LIVE_FRAMES, HostEvent, NoteEdge,
    fixture_socket, prepare_instrument, prepare_live_instrument,
};

#[path = "support/fixture.rs"]
mod fixture;

const LIMIT: Duration = Duration::from_secs(2);

fn next(events: &mpsc::Receiver<HostEvent>, deadline: Instant) -> HostEvent {
    events
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .expect("owner delivered the event before deadline")
}

#[test]
fn queued_parameter_events_precede_notes_at_offset_zero() {
    if !fixture::in_fixture(
        "queued_parameter_events_precede_notes_at_offset_zero",
        "fixture-events.clap",
    ) {
        return;
    }
    let mut instrument = prepare_live_instrument("ff.fixture", 48_000, 1, None).unwrap();
    let state = instrument.state_handle();
    assert!(state.queue_param(0, 64.0).unwrap());
    assert!(state.queue_param(1, 0.5).unwrap());
    // The fixture rejects a parameter event after a note at the same offset.
    assert!(
        instrument
            .process_live(
                BlockTime {
                    frame: 0,
                    beat: 0.0,
                    tempo: 120.0,
                    playing: true
                },
                0,
                1,
                &[NoteEdge {
                    frame: 0,
                    id: 0,
                    key: 60,
                    velocity: Some(127)
                }],
                &mut [].as_slice(),
                false,
            )
            .unwrap()
    );
    assert_eq!(instrument.sample(0), [0.25; 2]);
}

#[test]
fn socket_and_timers_run_without_audio_or_frames() {
    if !fixture::in_fixture(
        "socket_and_timers_run_without_audio_or_frames",
        "fixture-events.clap",
    ) {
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
fn offline_restart_keeps_the_first_block() {
    if !fixture::in_fixture(
        "offline_restart_keeps_the_first_block",
        "fixture-events.clap",
    ) {
        return;
    }
    let (socket, _peer) = UnixStream::pair().unwrap();
    let _events = fixture_socket(socket, false);
    // This fixture requests a callback and a restart the first time it starts.
    let mut instrument = prepare_instrument("ff.fixture.events", 48_000).unwrap();
    let note = NoteEdge {
        frame: 0,
        id: 0,
        key: 60,
        velocity: Some(127),
    };
    instrument
        .process(0, 1, &[note], &mut [].as_slice(), 120.0)
        .unwrap();
    assert_eq!(instrument.sample(0), [1.0; 2]);
    assert_eq!(FIXTURE_DEACTIVATIONS.load(Ordering::Relaxed), 1);
    assert!(FIXTURE_CALLBACKS.load(Ordering::Relaxed) > 0);
    drop(instrument);
    assert_eq!(FIXTURE_DEACTIVATIONS.load(Ordering::Relaxed), 2);
}

#[test]
fn audio_requests_restart_safely_and_retired_socket_can_be_reregistered() {
    if !fixture::in_fixture(
        "audio_requests_restart_safely_and_retired_socket_can_be_reregistered",
        "fixture-events.clap",
    ) {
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
                &mut [].as_slice(),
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
