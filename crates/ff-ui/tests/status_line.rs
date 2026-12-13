//! The top line stays in its slots as the window and transport change.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use egui::{Color32, FontId, Rect, Shape, TextStyle, epaint::TextShape, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::{Command, Mode, Root};
use ff_dsp::MeterFrame;
use ff_engine::{
    Session, Status,
    audio::AudioOptions,
    live::{Loop, TransportStatus},
};
use ff_ui::{App, Palette, UiOptions, transport_bar};

#[test]
fn the_window_shows_the_song_scale_without_displacing_the_master_meter() {
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let mut app = None;
    let mut harness = Harness::builder()
        .with_size(vec2(940.0, 600.0))
        .build_ui(|ui| {
            app.get_or_insert_with(|| {
                App::new(
                    ui.ctx(),
                    handle.clone(),
                    UiOptions {
                        parse_line: |line| anyhow::bail!("unexpected prompt: {line}"),
                        controller: None,
                    },
                )
            })
            .show(ui);
        });
    assert!(harness.query_by_label("D min").is_none());
    handle
        .execute(
            Command::ScaleSet {
                root: Root::D,
                mode: Mode::Minor,
            }
            .into(),
        )
        .result
        .unwrap();
    harness.step();
    let scale = harness.get_by_label("D min").rect();
    assert!(scale.left() >= harness.get_by_label_contains(" BPM").rect().right());

    for width in [940.0, 480.0, 240.0] {
        harness.set_size(vec2(width, 600.0)).step();
        let meter = harness.get_by_label("Master meter").rect();
        assert!(harness.query_by_label("Open").is_none());
        assert!(harness.query_by_label("Save").is_none());
        assert!(meter.width() > 2.0 * meter.height() && meter.bottom() < 40.0);
        assert!(
            (0.0..=16.0).contains(&(width - meter.right())),
            "{width}: {meter:?}"
        );
    }
    assert!(harness.query_by_label("D min").is_none());
    assert!(
        (240_u16..940).rev().step_by(4).any(|width| {
            harness.set_size(vec2(f32::from(width), 600.0)).step();
            harness.query_by_label("D min").is_none()
                && harness.query_by_label_contains(" beats").is_some()
        }),
        "the scale should drop before the beat total"
    );

    handle.execute(Command::ScaleClear.into()).result.unwrap();
    harness.set_size(vec2(940.0, 600.0)).step();
    assert!(harness.query_by_label("D min").is_none());
}

fn row() -> Harness<'static, Status> {
    let status = Status {
        name: "Night Shift".into(),
        project_path: Some("not-the-name.ffp".into()),
        revision: 1,
        dirty: true,
        undo_depth: 1,
        redo_depth: 0,
        pid: 0,
        transport: TransportStatus {
            playing: false,
            position: 3.0,
            insert_marker: 0.0,
            tempo: 20.0,
            loop_region: Loop {
                on: true,
                start: 0.0,
                end: 16.0,
            },
        },
        armed: Some("t7".into()),
        recording: false,
        click: true,
        count_in: false,
        midi: None,
        controller: ff_engine::ControllerStatus::default(),
        audio: None,
        audio_reason: None,
        input: ff_engine::input::InputStatus::default(),
        hum: ff_engine::HumStatus::default(),
        missing_audio: vec!["audio/loop.wav".into()],
        plugin_errors: BTreeMap::new(),
    };
    let mut meters = MeterFrame::default();
    meters.set_levels([], [0.0; 2], -23.7);
    let palette = Palette::default();
    Harness::builder()
        .allow_missing_glyphs()
        .with_size(vec2(1280.0, 44.0))
        .build_ui_state(
            move |ui, status| {
                ui.style_mut()
                    .text_styles
                    .insert(TextStyle::Body, FontId::monospace(12.0));
                transport_bar::draw(ui, status, &meters, &palette);
            },
            status,
        )
}

fn text<'a>(harness: &'a Harness<'_, Status>, label: &str) -> &'a TextShape {
    harness
        .output()
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            Shape::Text(text) if text.galley.text().trim() == label => Some(text),
            _ => None,
        })
        .expect("expected one painted status label")
}

fn color(text: &TextShape) -> Color32 {
    text.galley.job.sections[0].format.color
}

fn lamps(harness: &Harness<'_, Status>) -> Vec<(Rect, Color32)> {
    // The meter is to the right of the transport word, beat lamps and position.
    let bar = harness.get_by_label_contains(" beats").rect();
    harness
        .output()
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            Shape::Rect(rect)
                if rect.rect.right() < bar.left()
                    && rect.rect.width() > 1.0
                    && (rect.rect.width() - rect.rect.height()).abs() < 0.01 =>
            {
                Some((rect.rect, rect.fill))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn position_and_tempo_keep_their_slots_and_lamps_follow_transport() {
    let mut harness = row();
    let selection = Color32::from_rgb(0x33, 0x33, 0x33);
    let green = Color32::from_rgb(0x5f, 0xd7, 0x87);
    let red = Color32::from_rgb(0xff, 0x5f, 0x57);
    let initial = lamps(&harness);
    assert_eq!(
        initial.iter().map(|lamp| lamp.1).collect::<Vec<_>>(),
        [selection; 4]
    );
    assert_eq!(color(text(&harness, "STOP")), Palette::default().accent());
    let x = |harness: &Harness<'_, Status>, labels: [&str; 4]| {
        labels.map(|label| text(harness, label).pos.x)
    };
    let start = x(&harness, ["STOP", "1.4", "3.00 beats", "20.0 BPM"]);
    let meter = harness.get_by_label("Master meter").rect();
    for (position, tempo, recording, bar, total, bpm, lit) in [
        (40.0, 400.0, false, "11.1", "40.00 beats", "400.0 BPM", 0),
        (398.0, 120.0, false, "100.3", "398.00 beats", "120.0 BPM", 2),
        (3997.0, 20.0, true, "1000.2", "3997.00 beats", "20.0 BPM", 1),
        (100_000.0, 20.0, true, "…", "… beats", "20.0 BPM", 0),
    ] {
        let status = harness.state_mut();
        status.transport.playing = true;
        status.transport.position = position;
        status.transport.tempo = tempo;
        status.recording = recording;
        harness.step();
        assert_eq!(x(&harness, ["PLAY", bar, total, bpm]), start);
        assert_eq!(harness.get_by_label("Master meter").rect(), meter);
        assert_eq!(color(text(&harness, "PLAY")), green);
        if recording {
            assert_eq!(color(text(&harness, "REC")), red);
        } else {
            assert!(harness.query_by_label("REC").is_none());
        }
        let mut expected = initial.clone();
        expected[lit].1 = if recording { red } else { green };
        assert_eq!(lamps(&harness), expected);
    }
    harness.state_mut().transport.playing = false;
    harness.state_mut().recording = false;
    harness.step();
    assert_eq!(lamps(&harness), initial);
}

#[test]
fn unicode_project_name_keeps_its_dirty_mark_without_moving_the_meter() {
    let mut harness = row();
    harness.get_by_label("Night Shift*");
    let master = harness.get_by_label("Master meter").rect();
    let name = "夜明け🎵".repeat(100);
    harness.state_mut().name.clone_from(&name);
    harness.step();
    let painted = harness
        .output()
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            Shape::Text(text) => text
                .galley
                .text()
                .strip_suffix("…*")
                .map(|prefix| (prefix, text.visual_bounding_rect(), shape.clip_rect)),
            _ => None,
        })
        .unwrap();
    assert!(!painted.0.is_empty() && name.starts_with(painted.0));
    assert!(painted.1.right() <= painted.2.right() + 0.5);
    assert_eq!(harness.get_by_label("Master meter").rect(), master);
    harness.state_mut().dirty = false;
    harness.step();
    assert!(harness.query_by_label_contains("*").is_none());
}

#[test]
fn groups_drop_whole_and_warning_and_limiter_fit_on_the_same_row() {
    let mut harness = row();
    let warning = "missing audio: 1 file";
    assert_eq!(
        color(text(&harness, warning)),
        Color32::from_rgb(0xff, 0x5f, 0x57)
    );
    let limiter = text(&harness, "LIM -23.7");
    assert_eq!(color(limiter), Color32::from_rgb(0xff, 0xd6, 0x0a));
    let meter = harness.get_by_label("Master meter").rect();
    let limiter_right = limiter.visual_bounding_rect().right();
    assert!(
        limiter_right <= meter.left() + 0.5,
        "limiter's last digit extends to {limiter_right}, past the meter at {}",
        meter.left()
    );
    let mut seen = Vec::new();
    for width in (64_u16..=1280).rev().step_by(8) {
        harness.set_size(vec2(f32::from(width), 44.0)).step();
        let visible = ["*", "click on", " beats"]
            .map(|label| harness.query_by_label_contains(label).is_some());
        if seen.last() != Some(&visible) {
            seen.push(visible);
        }
        let meter = harness.get_by_label("Master meter").rect();
        let mut text_bounds: Vec<_> = harness
            .output()
            .shapes
            .iter()
            .filter_map(|shape| {
                let Shape::Text(text) = &shape.shape else {
                    return None;
                };
                assert_eq!(text.galley.rows.len(), 1, "{}", text.galley.text());
                Some(text.visual_bounding_rect().intersect(shape.clip_rect))
                    .filter(Rect::is_positive)
            })
            .collect();
        text_bounds.sort_by(|a, b| a.left().total_cmp(&b.left()));
        assert!(
            text_bounds
                .windows(2)
                .all(|pair| pair[0].right() <= pair[1].left())
        );
        assert!(
            text_bounds
                .iter()
                .all(|rect| rect.right() <= meter.left()
                    && rect.y_range().intersects(meter.y_range()))
        );
    }
    assert_eq!(
        seen,
        [
            [true, true, true],
            [false, true, true],
            [false, false, true],
            [false, false, false]
        ]
    );
}
