use std::{
    cell::RefCell,
    f32::consts::TAU,
    sync::Arc,
    time::{Duration, Instant},
};

use allocation_counter::measure;
use ff_core::{Command, Document, Project};
use ff_dsp::HumSpan;

use super::{Feed, InputFailure, NonZeroU16, stream};
use crate::{input::peaks, live::LiveEngine};

#[test]
fn hum_route_counts_in_flight_frames_discarded_at_a_reset() {
    let feed = Feed::default();
    let (mut writer, receiver, _) = stream();
    {
        let mut control = feed.lock();
        control.install(receiver);
        control.set_channel(NonZeroU16::new(1));
    }
    let reader = RefCell::new(feed.reader());
    // Pause this callback after it has claimed its positions, before it commits the ring.
    writer.publish(&[0.5], 1, Instant::now(), |sample| {
        assert_eq!(reader.borrow_mut().discard_pending(), 0);
        sample
    });
    let mut reader = reader.into_inner();
    assert!(reader.try_read(&mut [0.0]).is_none());
    assert_eq!(reader.skipped_frames(), 1);
}

#[test]
fn timestamped_reads_stop_at_callback_boundaries_even_without_a_gap() {
    let feed = Feed::default();
    let (writer, receiver, _) = stream();
    {
        let mut control = feed.lock();
        control.install(receiver);
        control.set_channel(NonZeroU16::new(1));
    }
    let (mut capture, _) = peaks::channel(1, writer);
    let mut reader = feed.reader();
    let first = Instant::now();
    let next = first + Duration::from_millis(10);
    capture.f32_at(&[0.5; 3], first);
    capture.f32_at(&[0.75; 4], next);
    let mut samples = [0.0; 8];
    let prefix = reader.try_read(&mut samples[..2]).unwrap();
    assert_eq!(
        (
            prefix.callback_at,
            prefix.callback_offset,
            prefix.callback_frames
        ),
        (first, 0, 3)
    );
    let rest = reader.try_read(&mut samples).unwrap();
    assert_eq!(
        (rest.callback_at, rest.callback_offset, rest.frames),
        (first, 2, 1)
    );
    let following = reader.try_read(&mut samples).unwrap();
    assert_eq!(
        (
            following.callback_at,
            following.callback_offset,
            following.frames
        ),
        (next, 0, 4)
    );
    assert!(!following.discontinuity);
}

fn allocation_free(f: impl FnOnce()) {
    let count = measure(f);
    assert_eq!(count.count_total, 0, "allocation on the hot path");
    assert_eq!(count.count_current, 0, "free on the hot path");
}

#[test]
fn hum_route_callbacks_ignore_reader_contention_but_fence_control_loss() {
    let mut doc = Document::new(Project::new("routed callback test"));
    for (command, args) in [
        ("patch new", &["direct"][..]),
        ("cable add", &["direct", "note.vel", "out.in"]),
        ("track add", &["voice", "--patch", "direct"]),
    ] {
        doc.execute(Command::parse_text(command, args).unwrap())
            .unwrap();
    }
    let (mut output, mut engine) = LiveEngine::new(doc.project(), 48_000, Arc::default());
    let feed = Feed::default();
    let (writer, receiver, errors) = stream();
    {
        let mut control = feed.lock();
        control.install(receiver);
        control.set_channel(NonZeroU16::new(2));
    }
    let mut reader = feed.reader();
    let (mut capture, _) = peaks::channel(2, writer);
    let mut worker = engine.attach_hum(reader.validity()).unwrap();
    let clock = worker.clock();
    let mut rendered = [0.0; 4096];
    allocation_free(|| output.process(&mut rendered));

    let pcm: Vec<f32> = (0..4096)
        .flat_map(|i| [0.0, (i as f32 * 440.0 * TAU / 44_100.0).sin() * 0.5])
        .collect();
    allocation_free(|| capture.f32(&pcm));
    let mut mono = [0.0; 4096];
    let span = reader.try_read(&mut mono).unwrap();
    worker.push(
        clock.stamp().unwrap(),
        HumSpan {
            generation: span.generation,
            first_frame: span.first_frame,
            rate: 44_100,
            discontinuity: false,
            samples: &mono[..span.frames],
        },
    );
    let control = feed.lock(); // A status snapshot can briefly hold this lock.
    assert!(!reader.is_current(span.generation));
    allocation_free(|| output.process(&mut rendered));
    assert!(rendered[4095].abs() > 0.1);
    assert_eq!(worker.held_pitch(), Some(69));

    let oversized = vec![0.5; 2 * 12000];
    allocation_free(|| capture.f32(&oversized));
    allocation_free(|| errors.report(InputFailure::Disconnected));
    // Still contended, no new PCM or owner poll. Only the real invalidation releases the key.
    allocation_free(|| output.process(&mut rendered));
    assert!(rendered[4095].abs() < f32::EPSILON);
    assert_eq!(worker.held_pitch(), None);
    drop(control);
    reader.release();
    engine.disable_hum();
    allocation_free(|| output.process(&mut rendered));
    engine.reclaim();
}
