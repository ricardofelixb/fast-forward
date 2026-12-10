//! Live meter sampling and display without an audio device.
#![forbid(unsafe_code)]

use std::{cell::Cell, sync::Arc, time::Duration};

use allocation_counter::measure;
use egui::{Color32, Key, Rect, Shape, ViewportId, pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::{Command, Document, Project};
use ff_dsp::{METER_FLOOR_DBFS, MeterBank, MeterFrame, SAMPLE_RATE};
use ff_engine::{
    Session, SessionHandle,
    audio::AudioOptions,
    live::{LiveEngine, TransportCommand},
};
use ff_ui::{App, Palette, UiOptions, live_meters::LiveMeters};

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

const SELECTION: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
const FOREGROUND: Color32 = Color32::from_rgb(0xe6, 0xe6, 0xe6);
const GREEN: Color32 = Color32::from_rgb(0x5f, 0xd7, 0x87);
const YELLOW: Color32 = Color32::from_rgb(0xff, 0xd6, 0x0a);
const RED: Color32 = Color32::from_rgb(0xff, 0x5f, 0x57);

fn fills<T>(harness: &Harness<'_, T>, within: Rect, color: Color32) -> Vec<Rect> {
    harness
        .output()
        .shapes
        .iter()
        .filter_map(|item| match &item.shape {
            Shape::Rect(shape) if shape.fill == color && within.contains_rect(shape.rect) => {
                assert_eq!(shape.corner_radius, egui::CornerRadius::ZERO);
                Some(shape.rect)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn headers_paint_independent_fills_and_a_falling_mark_inside_each_well() {
    let palette = Palette::default();
    let slot = Rect::from_min_size(pos2(30.0, 30.0), vec2(12.0, 32.0));
    let mut frame = MeterFrame::default();
    let mut meters = LiveMeters::default();
    frame.set_levels([("t1", [-8.0, -2.0].map(amplitude))], [0.0; 2], 0.0);
    assert!(meters.update(&frame, 0.0).is_some());
    frame.set_levels(
        [
            ("t1", [-24.0, -6.0].map(amplitude)),
            ("t2", [amplitude(-2.0), amplitude(-60.0)]),
        ],
        [0.0; 2],
        0.0,
    );
    assert!(meters.update(&frame, 0.1).is_some());
    let live = Harness::new_ui(|ui| {
        meters.draw_header(ui.painter(), slot, &frame, "t1", &palette);
    });
    let wells = fills(&live, slot, SELECTION);
    assert_eq!(wells.len(), 2);
    assert!(wells[0].right() < wells[1].left());
    assert_eq!(wells[0].size(), wells[1].size());
    let marks = fills(&live, slot, FOREGROUND);
    assert_eq!(marks.len(), 2);
    for (channel, (color, fraction)) in [(GREEN, 0.6), (YELLOW, 0.9)].into_iter().enumerate() {
        let well = wells[channel];
        let bars = fills(&live, slot, color);
        assert_eq!(bars.len(), 1);
        let bar = bars[0];
        let mark = marks[channel];
        assert!(well.contains_rect(bar) && well.contains_rect(mark));
        assert!((bar.height() / well.height() - fraction).abs() < 1e-4);
        assert!((bar.bottom() - well.bottom()).abs() < 1e-4);
        assert!((mark.height() - 1.0).abs() < 1e-4);
        assert!(mark.top() <= bar.top());
    }
    assert!(marks[0].bottom() < fills(&live, slot, GREEN)[0].top());

    for (id, red) in [("t2", 1), ("t99", 0)] {
        let harness = Harness::new_ui(|ui| {
            meters.draw_header(ui.painter(), slot, &frame, id, &palette);
        });
        assert_eq!(fills(&harness, slot, SELECTION).len(), 2);
        assert_eq!(fills(&harness, slot, RED).len(), red);
        assert_eq!(fills(&harness, slot, FOREGROUND).len(), red);
        assert_eq!(fills(&harness, slot, GREEN), []);
        assert_eq!(fills(&harness, slot, YELLOW), []);
    }
}

#[test]
fn envelope_signal_uses_the_selected_track_and_respects_reduced_motion() {
    let session = no_audio();
    for name in ["Lead", "Bass"] {
        session
            .execute(Command::parse_text("track add", &[name]).unwrap().into())
            .result
            .unwrap();
    }
    for motion in [false, true] {
        let peak = Cell::new(0.0);
        let mut app = None;
        let mut ui = Harness::builder()
            .with_size(vec2(940.0, 760.0))
            .build_ui(|ui| {
                let app = app.get_or_insert_with(|| {
                    let mut app = App::new(
                        ui.ctx(),
                        session.clone(),
                        UiOptions {
                            parse_line: |line| anyhow::bail!("unexpected prompt: {line}"),
                            controller: None,
                        },
                    );
                    app.set_motion_enabled(motion);
                    app
                });
                app.show_with_meter_reading(ui, |frame| {
                    frame.set_levels([("t1", [peak.get(); 2]), ("t2", [0.5; 2])], [0.5; 2], 0.0);
                });
            });
        ui.key_press(Key::I);
        ui.step();
        ui.get_by_label("IDLE");
        let activity_width = |ui: &Harness<'_>| {
            let envelope = ui.get_by_label("ADSR envelope").rect();
            ui.output()
                .shapes
                .iter()
                .find_map(|item| match &item.shape {
                    Shape::LineSegment {
                        points: [left, right],
                        stroke,
                    } if (stroke.width - 2.0).abs() < f32::EPSILON
                        && envelope.contains(*left)
                        && envelope.contains(*right) =>
                    {
                        Some(right.x - left.x)
                    }
                    _ => None,
                })
        };
        assert_eq!(activity_width(&ui), None);
        peak.set(0.02);
        ui.step();
        ui.get_by_label("SIGNAL");
        let quiet = activity_width(&ui).unwrap();
        peak.set(0.5);
        ui.step();
        let loud = activity_width(&ui).unwrap();
        if motion {
            assert!(loud > quiet);
        } else {
            assert_eq!(loud.to_bits(), quiet.to_bits());
        }
        peak.set(0.0);
        ui.step();
        ui.get_by_label("IDLE");
        assert_eq!(activity_width(&ui), None);
    }
}

#[test]
fn a_stopped_silent_window_does_not_schedule_meter_repaints() {
    let session = no_audio();
    for args in [&["Lead"][..], &["Bass"], &["Drums", "--audio"]] {
        session
            .execute(Command::parse_text("track add", args).unwrap().into())
            .result
            .unwrap();
    }
    let mut app = None;
    let mut harness = Harness::new_ui(|ui| {
        app.get_or_insert_with(|| {
            App::new(
                ui.ctx(),
                session.clone(),
                UiOptions {
                    parse_line: |line| anyhow::bail!("unexpected prompt: {line}"),
                    controller: None,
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
    for (id, name) in [("t1", "Lead"), ("t2", "Bass"), ("t3", "Drums")] {
        let row = harness
            .get_by_label_contains(&format!("{id} {name}"))
            .rect();
        let meter = row.with_min_x(row.right() - 12.0);
        let wells = fills(&harness, meter, SELECTION);
        assert_eq!(wells.len(), 2);
        assert!(wells[0].right() < wells[1].left());
        for flag in ["mute", "solo"] {
            let cell = harness.get_by_label(&format!("{flag} {id}")).rect();
            assert!(row.contains_rect(cell) && cell.right() < meter.left());
        }
    }
}
