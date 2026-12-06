//! The routed reader uses the input clock, not the playback clock.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;
#[path = "support/input.rs"]
mod fake;

use std::time::Duration;

use ff_core::{Command, Document, Project, Ticks};
use ff_engine::{
    input::{InputFailure, InputFormat, InputRouteState, InputSpan},
    live::TransportCommand,
};

use fake::{FakeInput, command, select};

#[test]
fn attaching_while_off_does_not_open_an_input_and_only_one_reader_can_attach() {
    let (fake, session) = FakeInput::session();
    command(&session, "track add", &["voice"]);
    command(&session, "track input", &["t1", "2"]);
    let mut reader = session.attach_input("t1").unwrap();
    assert!(fake.is_empty());
    assert_eq!(reader.snapshot().unwrap().state, InputRouteState::DeviceOff);
    assert_eq!(reader.try_read(&mut [0.0; 4]), None);
    assert_eq!(session.attach_input("t1").unwrap_err().code, "input_busy");

    select(&session);
    let route = reader.snapshot().unwrap();
    assert_eq!(route.state, InputRouteState::Active);
    assert_eq!(route.track, "t1");
    assert_eq!(route.device_id.as_deref(), Some(fake::ID));
    assert_eq!(route.channel.map(std::num::NonZeroU16::get), Some(2));
    assert_eq!(route.sample_rate_hz, Some(44_100));
    let mut output = [0.0; 4];
    assert_eq!(reader.try_read(&mut output), None);
    fake.samples(0, |input| {
        input.i16(&[i16::MIN, 8192, 0, -16384, 1, 32767, -1])
    });
    assert_eq!(
        reader.try_read(&mut output[..2]),
        Some(InputSpan {
            generation: route.generation,
            first_frame: 0,
            frames: 2,
            discontinuity: true,
        })
    );
    assert_eq!(&output[..2], &[0.25, -0.5]);
    assert_eq!(
        reader.try_read(&mut output),
        Some(InputSpan {
            generation: route.generation,
            first_frame: 2,
            frames: 1,
            discontinuity: false,
        })
    );
    assert_eq!(output[0], f32::from(i16::MAX) / 32768.0);
}

#[test]
fn route_changes_fence_queued_samples_even_when_project_and_device_ids_are_reused() {
    let (fake, session) = FakeInput::session_with_format(InputFormat::U16);
    command(&session, "track add", &["voice"]);
    command(&session, "track input", &["t1", "2"]);
    select(&session);
    let mut reader = session.attach_input("t1").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("replacement.ffp");
    command(&session, "save", &[path.to_str().unwrap()]);
    let mut generation = reader.snapshot().unwrap().generation;
    let mut out = [0.0; 12];

    for (name, args, state, sample) in [
        (
            "track input",
            &["t1", "1"][..],
            InputRouteState::Active,
            Some(-1.0),
        ),
        ("undo", &[], InputRouteState::Active, Some(0.5)),
        (
            "track input",
            &["t1", "3"],
            InputRouteState::ChannelUnavailable,
            None,
        ),
        (
            "track input",
            &["t1", "off"],
            InputRouteState::ChannelOff,
            None,
        ),
        ("track remove", &["t1"], InputRouteState::TrackMissing, None),
        ("undo", &[], InputRouteState::ChannelOff, None),
        (
            "open",
            &[path.to_str().unwrap(), "--discard"],
            InputRouteState::Active,
            Some(0.5),
        ),
        (
            "open",
            &[path.to_str().unwrap()],
            InputRouteState::Active,
            Some(0.5),
        ),
    ] {
        fake.samples(0, |input| input.u16(&[7000, 7000, 8000, 8000]));
        command(&session, name, args);
        let route = reader.snapshot().unwrap();
        assert_eq!(route.state, state, "{name} {args:?}");
        assert!(route.generation > generation, "{name} {args:?}");
        assert!(!reader.is_current(generation));
        assert_eq!(reader.try_read(&mut out), None);
        generation = route.generation;
        fake.samples(0, |input| input.u16(&[0, 49152]));
        if let Some(value) = sample {
            assert_eq!(
                reader.try_read(&mut out),
                Some(InputSpan {
                    generation,
                    first_frame: 0,
                    frames: 1,
                    discontinuity: true,
                })
            );
            assert_eq!(out[0], value);
        } else {
            assert_eq!(reader.try_read(&mut out), None);
        }
    }

    command(&session, "track add", &["rebind"]);
    command(&session, "track input", &["t2", "1"]);
    reader.release();
    fake.samples(0, |input| input.u16(&[0, 49152]));
    let mut next = session.attach_input("t2").unwrap();
    drop(reader); // A released reader cannot detach its successor.
    let route = next.snapshot().unwrap();
    assert_eq!(route.track, "t2");
    assert!(route.generation > generation);
    assert_eq!(next.try_read(&mut out), None);
    fake.samples(0, |input| input.u16(&[16384, 32768]));
    assert_eq!(
        next.try_read(&mut out),
        Some(InputSpan {
            generation: route.generation,
            first_frame: 0,
            frames: 1,
            discontinuity: true,
        })
    );
    assert_eq!(out[0], -0.5);
}

#[test]
fn overflow_keeps_the_prefix_and_loss_survives_a_full_ring_and_restart() {
    let (fake, session) = FakeInput::session_with_format(InputFormat::F32);
    command(&session, "track add", &["voice"]);
    command(&session, "track input", &["t1", "2"]);
    select(&session);
    let mut reader = session.attach_input("t1").unwrap();
    let generation = reader.snapshot().unwrap().generation;
    let mut source = vec![0.25; 2 * 8200];
    source[2 * 8191 + 1] = -0.5;
    source[2 * 8199 + 1] = -1.0; // This frame is dropped from the feed, not the peaks.
    fake.samples(0, |input| input.f32(&source));
    fake.samples(0, |input| input.f32(&[0.0, -1.0, 0.0, -1.0]));
    assert_eq!(session.status().input.dropped_frames, 10);
    assert_eq!(session.status().input.peaks_dbfs[1], Some(0.0));

    let mut out = vec![0.0; 8195];
    assert_eq!(
        reader.try_read(&mut out[..3]),
        Some(InputSpan {
            generation,
            first_frame: 0,
            frames: 3,
            discontinuity: true,
        })
    );
    fake.samples(0, |input| {
        input.f32(&[0.0, 0.75, 0.0, 0.5, 0.0, 0.125, 0.0, -1.0])
    });
    assert_eq!(
        reader.try_read(&mut out),
        Some(InputSpan {
            generation,
            first_frame: 3,
            frames: 8189,
            discontinuity: false,
        })
    );
    assert_eq!(out[8188], -0.5);
    assert_eq!(
        reader.try_read(&mut out),
        Some(InputSpan {
            generation,
            first_frame: 8202,
            frames: 3,
            discontinuity: true,
        })
    );
    assert_eq!(&out[..3], &[0.75, 0.5, 0.125]);
    assert_eq!(reader.snapshot().unwrap().dropped_frames, 11);

    fake.samples(0, |input| input.f32(&source));
    fake.report(0, InputFailure::Xrun);
    assert!(!reader.is_current(generation));
    let after_xrun = reader.snapshot().unwrap();
    assert_eq!(after_xrun.state, InputRouteState::Active);
    assert_eq!(after_xrun.xruns, 1);
    assert_eq!(after_xrun.dropped_frames, 19);
    assert_eq!(reader.try_read(&mut out), None);
    fake.samples(0, |input| input.f32(&[0.0, 0.5]));
    assert_eq!(
        reader.try_read(&mut out),
        Some(InputSpan {
            generation: after_xrun.generation,
            first_frame: 0,
            frames: 1,
            discontinuity: true,
        })
    );

    fake.samples(0, |input| input.f32(&source));
    fake.report(0, InputFailure::Disconnected);
    // No final data callback and no drain are needed to publish route loss.
    let lost = reader.snapshot().unwrap();
    assert_eq!(
        lost.state,
        InputRouteState::DeviceUnavailable(InputFailure::Disconnected)
    );
    assert!(lost.generation > after_xrun.generation);
    assert!(!reader.is_current(after_xrun.generation));
    assert_eq!(reader.try_read(&mut out), None);
    select(&session);
    let restarted = reader.snapshot().unwrap();
    assert_eq!(restarted.state, InputRouteState::Active);
    assert!(restarted.generation > lost.generation);
    fake.report(0, InputFailure::Xrun);
    fake.report(0, InputFailure::Invalidated);
    fake.samples(0, |input| input.f32(&source));
    assert_eq!(reader.try_read(&mut out), None);
    assert_eq!(reader.snapshot().unwrap(), restarted);
    assert_eq!(restarted.dropped_frames, 27);
    assert_eq!(restarted.xruns, 1);
    fake.samples(1, |input| input.f32(&[0.0, -0.25]));
    assert_eq!(
        reader.try_read(&mut out),
        Some(InputSpan {
            generation: restarted.generation,
            first_frame: 0,
            frames: 1,
            discontinuity: true,
        })
    );
    assert_eq!(out[0], -0.25);
    command(&session, "input off", &[]);
    assert_eq!(reader.snapshot().unwrap().state, InputRouteState::DeviceOff);
    assert_eq!(session.status().input.dropped_frames, 27);
    assert_eq!(session.status().input.xruns, 1);
}

#[test]
fn a_test_marker_uses_the_next_output_boundary_after_seek_and_loop_wrap() {
    let (fake, session) = FakeInput::session();
    command(&session, "track add", &["voice"]);
    command(&session, "track input", &["t1", "2"]);
    select(&session);
    let mut reader = session.attach_input("t1").unwrap();
    let mut document = Document::new(Project::new("independent output clock"));
    for (name, args) in [
        ("track add", &["voice"][..]),
        ("tempo set", &["120"]),
        ("loop set", &["1", "2"]),
        ("loop on", &[]),
    ] {
        document
            .execute(Command::parse_text(name, args).unwrap())
            .unwrap();
    }
    let (mut output, mut playback) = engine::new(document.project(), 48_000);
    let mut midi = playback.midi_router();
    let mut out = [0.0; 12_000];
    let source = [0; 882];
    let mut mono = [0.0; 441];
    let route = reader.snapshot().unwrap();

    // The fake capture stamps two 10 ms callbacks using its own nonzero origin.
    // The capture API deliberately does not use that origin or the output clock.
    let mut capture_time = Duration::from_secs(10);
    let mut capture = |stamp| {
        assert_eq!(stamp, capture_time);
        fake.samples(0, |input| input.i16(&source));
        capture_time += Duration::from_millis(10);
    };
    capture(Duration::from_secs(10));
    let first = reader.try_read(&mut mono).unwrap();
    assert_eq!(first.first_frame, 0);
    assert_eq!(first.frames, 441);
    assert_eq!(route.sample_rate_hz, Some(44_100));
    assert!(first.discontinuity);
    assert_eq!(playback.status().position.to_bits(), 0.0_f64.to_bits());

    playback.transport(TransportCommand::Seek(Ticks::try_from(1.75).unwrap()));
    assert!(playback.record());
    output.process(&mut out); // 6,000 output frames advance a quarter beat and wrap to 1.
    assert_eq!(playback.status().position.to_bits(), 1.0_f64.to_bits());
    capture(Duration::from_millis(10_010));
    let next = reader.try_read(&mut mono).unwrap();
    assert_eq!(next.generation, first.generation);
    assert_eq!(next.first_frame, 441);
    assert!(!next.discontinuity);
    assert!(reader.is_current(next.generation));

    // MIDI is just the test marker. No detector or input-to-song scaling is involved.
    midi.handle(&[0x90, 60, 99]);
    assert!(!playback.commit_recording(&mut document).unwrap());
    output.process(&mut out);
    midi.handle(&[0x80, 60, 0]);
    playback.transport(TransportCommand::Stop);
    output.process(&mut out);
    assert!(playback.commit_recording(&mut document).unwrap());
    let notes = document.project().tracks()[0].notes();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].start(), Ticks::try_from(1.0).unwrap());
    assert_eq!(notes[0].length(), Ticks::try_from(0.25).unwrap());
}
