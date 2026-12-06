//! Live meter sampling and display without an audio device.
#![forbid(unsafe_code)]

use std::{sync::Arc, time::Duration};

use allocation_counter::measure;
use egui::ViewportId;
use egui_kittest::Harness;
use ff_core::{Command, Document, Project};
use ff_dsp::{METER_FLOOR_DBFS, MeterBank, MeterFrame, SAMPLE_RATE};
use ff_engine::{
    Session, SessionHandle,
    audio::AudioOptions,
    live::{LiveEngine, TransportCommand},
};
use ff_ui::{App, UiOptions, live_meters::LiveMeters};

fn no_audio() -> SessionHandle {
    Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .expect("start a session without devices")
}

fn amplitude(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

fn assert_peak(actual: [f32; 2], expected: [f32; 2]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 1e-4, "{actual} != {expected}");
    }
}

#[test]
fn stereo_marks_rise_immediately_decay_at_40_db_per_second_and_stop_at_floor() {
    let mut frame = MeterFrame::default();
    let mut meters = LiveMeters::default();
    let tick = Some(Duration::from_millis(33));
    let floor = METER_FLOOR_DBFS;
    assert_eq!(meters.update(&frame, 0.0), None);

    frame.set_levels([("t1", [-6.0, -18.0].map(amplitude))], [0.1, 0.0], 0.0);
    assert_eq!(meters.update(&frame, 1.0), tick);
    assert_peak(meters.peak_dbfs("t1"), [-6.0, -18.0]);
    assert_peak(meters.peak_dbfs("master"), [-20.0, floor]);
    assert_peak(meters.peak_dbfs("t2"), [floor; 2]);

    frame.set_levels([("t1", [0.0, amplitude(-9.0)])], [0.0; 2], 0.0);
    assert_eq!(meters.update(&frame, 1.25), tick);
    assert_peak(meters.peak_dbfs("t1"), [-16.0, -9.0]);
    assert_peak(meters.peak_dbfs("master"), [-30.0, floor]);
    assert_eq!(meters.update(&frame, 1.5), tick);
    assert_peak(meters.peak_dbfs("t1"), [-26.0, -9.0]);

    frame.set_levels([("t1", [0.0; 2])], [0.0; 2], 0.0);
    assert_eq!(meters.update(&frame, 2.75), tick);
    assert_peak(meters.peak_dbfs("t1"), [floor, -59.0]);
    assert_eq!(meters.update(&frame, 2.875), None);
    assert_peak(meters.peak_dbfs("t1"), [floor; 2]);

    frame.set_levels([], [0.0; 2], -0.2);
    assert_eq!(meters.update(&frame, 3.0), tick);
    frame.set_levels([], [0.0; 2], -0.1);
    assert_eq!(meters.update(&frame, 3.125), None);
}

#[test]
fn peak_marks_follow_ids_through_reordering_but_do_not_survive_removal() {
    let mut frame = MeterFrame::default();
    let mut meters = LiveMeters::default();
    let floor = [METER_FLOOR_DBFS; 2];
    frame.set_levels([("t1", [1.0, 0.0]), ("r1", [0.0, 1.0])], [0.0; 2], 0.0);
    assert!(meters.update(&frame, 1.0).is_some());
    frame.set_levels([("r1", [0.0; 2]), ("t1", [0.0; 2])], [0.0; 2], 0.0);
    assert!(meters.update(&frame, 1.25).is_some());
    assert_peak(meters.peak_dbfs("r1"), [floor[0], -10.0]);
    assert_peak(meters.peak_dbfs("t1"), [-10.0, floor[0]]);

    frame.set_levels([("t2", [0.0; 2]), ("r1", [0.0; 2])], [0.0; 2], 0.0);
    assert!(meters.update(&frame, 1.5).is_some());
    assert_peak(meters.peak_dbfs("t1"), floor);
    assert_peak(meters.peak_dbfs("t2"), floor);
    assert_peak(meters.peak_dbfs("r1"), [floor[0], -20.0]);
    frame.set_levels([("t1", [0.0; 2])], [0.0; 2], 0.0);
    assert_eq!(meters.update(&frame, 1.75), None);
    assert_peak(meters.peak_dbfs("t1"), floor);
}

#[test]
fn live_and_no_audio_sampling_lookup_and_decay_do_not_allocate() {
    let mut project = Document::new(Project::new("Meter allocation test"));
    let silent = no_audio();
    for (name, args) in [
        ("track add", &["lead"][..]),
        ("return add", &["room"]),
        ("note add", &["t1", "C4", "0", "2"]),
    ] {
        project
            .execute(Command::parse_text(name, args).unwrap())
            .unwrap();
        silent
            .execute(Command::parse_text(name, args).unwrap().into())
            .result
            .unwrap();
    }
    let bank = Arc::new(MeterBank::default());
    let (mut renderer, mut input) =
        LiveEngine::new(project.project(), SAMPLE_RATE, Arc::clone(&bank));
    input.transport(TransportCommand::Play);
    renderer.process(&mut [0.0; 2048]);
    let mut frame = MeterFrame::default();
    let mut meters = LiveMeters::default();
    let allocations = measure(|| {
        for step in 0..64 {
            let time = f64::from(step);
            bank.read_into(&mut frame);
            assert!(frame.level("t1")[0] > 0.0);
            assert!(frame.level("master")[0] > 0.0);
            assert!(meters.update(&frame, time).is_some());
            let peak = meters.peak_dbfs("t1")[0];
            silent.meters_into(&mut frame);
            assert_eq!(frame.level("t1").map(f32::to_bits), [0; 2]);
            assert_eq!(frame.level("r1").map(f32::to_bits), [0; 2]);
            assert!(meters.update(&frame, time + 0.125).is_some());
            assert!(meters.peak_dbfs("t1")[0] < peak);
        }
    });
    assert_eq!(allocations.count_total, 0);
}

#[test]
fn a_stopped_silent_window_does_not_schedule_meter_repaints() {
    let session = no_audio();
    let mut app = None;
    let mut harness = Harness::new_ui(|ui| {
        app.get_or_insert_with(|| {
            App::new(
                ui.ctx(),
                session.clone(),
                UiOptions {
                    parse_line: |line| anyhow::bail!("unexpected prompt: {line}"),
                },
            )
        })
        .show(ui);
    });
    harness.run();
    assert_eq!(
        harness.output().viewport_output[&ViewportId::ROOT].repaint_delay,
        Duration::MAX
    );
}
