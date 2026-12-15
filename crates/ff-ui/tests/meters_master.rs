//! The same meter sample drives all visible wells and their peak marks.
#![forbid(unsafe_code)]

use egui::{Color32, Key, Rect, Shape, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::Command;
use ff_engine::{Session, audio::AudioOptions};
use ff_ui::{App, UiOptions};

const SELECTION: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
const FOREGROUND: Color32 = Color32::from_rgb(0xe6, 0xe6, 0xe6);
const GREEN: Color32 = Color32::from_rgb(0x5f, 0xd7, 0x87);
const YELLOW: Color32 = Color32::from_rgb(0xff, 0xd6, 0x0a);
const RED: Color32 = Color32::from_rgb(0xff, 0x5f, 0x57);

fn amplitude(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

fn advance(ui: &mut Harness<'_, Reading>, time: f64) {
    ui.input_mut().time = Some(time);
    ui.step();
}

struct Reading {
    app: Option<App>,
    master: [f32; 2],
}

#[derive(Clone, Copy)]
struct Band {
    fill: Option<f32>,
    mark: Mark,
}

#[derive(Clone, Copy)]
enum Mark {
    Peak(f32),
    Over,
    Hidden,
}

fn close_to(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 1e-4, "{actual} != {expected}");
}

fn assert_bands(
    ui: &Harness<'_, Reading>,
    slot: Rect,
    vertical: bool,
    fraction: fn(f32) -> f32,
    expected: [Band; 2],
) {
    let rects: Vec<_> = ui
        .output()
        .shapes
        .iter()
        .filter_map(|item| match &item.shape {
            Shape::Rect(shape) if slot.contains_rect(shape.rect) => Some(shape),
            _ => None,
        })
        .collect();
    let wells: Vec<_> = rects
        .iter()
        .filter(|shape| shape.fill == SELECTION && shape.rect.is_positive())
        .map(|shape| shape.rect)
        .collect();
    assert_eq!(wells.len(), 2, "wells within {slot:?}: {wells:?}");

    // Compare both orientations in units of distance from the quiet end of the well.
    for (well, expected) in wells.into_iter().zip(expected) {
        let span = if vertical {
            well.height()
        } else {
            well.width()
        };
        let axis = |rect: Rect| {
            if vertical {
                [well.bottom() - rect.bottom(), well.bottom() - rect.top()]
            } else {
                [rect.left() - well.left(), rect.right() - well.left()]
            }
        };
        let mut markings = rects
            .iter()
            .filter(|shape| well.contains_rect(shape.rect) && shape.fill != SELECTION);
        if let Some(db) = expected.fill {
            let fill = markings.next().expect("live fill");
            let color = if db > -3.0 {
                RED
            } else if db >= -12.0 {
                YELLOW
            } else {
                GREEN
            };
            assert_eq!(fill.fill, color);
            let [start, end] = axis(fill.rect);
            close_to(start, 0.0);
            close_to(end / span, fraction(db));
        }
        let (color, width, end) = match expected.mark {
            Mark::Peak(db) => (FOREGROUND, 1.0, (span * fraction(db)).max(1.0)),
            Mark::Over => (RED, 2.0, span),
            Mark::Hidden => {
                assert!(markings.next().is_none(), "expected a silent well");
                continue;
            }
        };
        let marker = markings.next().expect("peak or over mark");
        assert_eq!(marker.fill, color);
        let [start, actual_end] = axis(marker.rect);
        close_to(actual_end - start, width);
        close_to(actual_end, end);
        let cross = if vertical {
            marker.rect.x_range() == well.x_range()
        } else {
            marker.rect.y_range() == well.y_range()
        };
        assert!(cross, "mark should span the band");
        assert!(markings.next().is_none(), "only one mark per band");
    }
}

fn fraction(db: f32) -> f32 {
    ((db + 60.0) / 60.0).clamp(0.0, 1.0)
}

fn mixer_fraction(db: f32) -> f32 {
    let ticks = [-60.0, -36.0, -24.0, -18.0, -12.0, -6.0, 0.0, 6.0];
    let intervals: f32 = ticks
        .windows(2)
        .map(|span| ((db - span[0]) / (span[1] - span[0])).clamp(0.0, 1.0))
        .sum();
    intervals / 7.0
}

fn assert_master(ui: &Harness<'_, Reading>, expected: [Band; 2], drawer_open: bool) {
    assert_bands(
        ui,
        ui.get_by_label("Master meter").rect(),
        false,
        fraction,
        expected,
    );
    assert_eq!(ui.query_by_label("Mixer").is_some(), drawer_open);
    if drawer_open {
        assert_strip(ui, "master", expected);
    }
}

fn assert_strip(ui: &Harness<'_, Reading>, id: &str, expected: [Band; 2]) {
    let meter = ui.get_by_label(&format!("Stereo meter {id}")).rect();
    assert_bands(ui, meter, true, mixer_fraction, expected);
}

#[test]
fn live_overs_clear_but_the_same_peaks_fall_in_both_masters_even_with_the_drawer_closed() {
    let session = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    for (name, arg) in [("track add", "Lead"), ("return add", "Room")] {
        session
            .execute(Command::parse_text(name, &[arg]).unwrap().into())
            .result
            .unwrap();
    }
    let mut ui = Harness::builder()
        .with_size(vec2(940.0, 600.0))
        .with_step_dt(0.0)
        .build_ui_state(
            move |ui, reading: &mut Reading| {
                reading
                    .app
                    .get_or_insert_with(|| {
                        App::new(
                            ui.ctx(),
                            session.clone(),
                            UiOptions {
                                parse_line: |line| anyhow::bail!("unexpected prompt: {line}"),
                                controller: None,
                            },
                        )
                    })
                    .show_with_meter_reading(ui, |frame| {
                        let [left, right] = reading.master;
                        frame.set_levels(
                            [("t1", [right, left]), ("r1", [1.0, amplitude(-60.0)])],
                            reading.master,
                            0.0,
                        );
                    });
            },
            Reading {
                app: None,
                master: [2.0, amplitude(-18.0)],
            },
        );
    ui.key_press(Key::X);
    advance(&mut ui, 0.0);
    assert_initial_levels(&ui);

    ui.state_mut().master = [0.0, amplitude(-30.0)];
    let left = |db| Band {
        fill: None,
        mark: Mark::Peak(db),
    };
    let right = |db| Band {
        fill: Some(-30.0),
        mark: Mark::Peak(db),
    };
    advance(&mut ui, 0.125);
    assert_master(
        &ui,
        [left(20.0 * 2.0_f32.log10() - 5.0), right(-23.0)],
        true,
    );

    ui.key_press(Key::X);
    advance(&mut ui, 0.25);
    assert_master(
        &ui,
        [left(20.0 * 2.0_f32.log10() - 10.0), right(-28.0)],
        false,
    );
    ui.key_press(Key::X);
    advance(&mut ui, 0.5);
    assert_master(
        &ui,
        [left(20.0 * 2.0_f32.log10() - 20.0), right(-30.0)],
        true,
    );

    ui.state_mut().master = [0.0; 2];
    advance(&mut ui, 2.0);
    assert_master(&ui, [SILENT; 2], true);
}

const SILENT: Band = Band {
    fill: None,
    mark: Mark::Hidden,
};

fn assert_initial_levels(ui: &Harness<'_, Reading>) {
    let over = Band {
        fill: Some(6.0),
        mark: Mark::Over,
    };
    let right = Band {
        fill: Some(-18.0),
        mark: Mark::Peak(-18.0),
    };
    assert_master(ui, [over, right], true);
    let header = ui.get_by_label_contains("t1 Lead").rect();
    assert_bands(
        ui,
        header.with_min_x(header.right() - 12.0),
        true,
        fraction,
        [right, over],
    );
    assert_strip(ui, "t1", [right, over]);
    let full = Band {
        fill: Some(0.0),
        mark: Mark::Peak(0.0),
    };
    assert_strip(ui, "r1", [full, SILENT]);
    ui.get_by_label("0.0 dBFS");
    assert_eq!(ui.query_all_by_label("6.0 dBFS").count(), 2);
}
