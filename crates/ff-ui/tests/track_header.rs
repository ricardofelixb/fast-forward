//! Track headers as painted and operated in a device-free session.
#![forbid(unsafe_code)]

#[path = "fixtures/roll.rs"]
#[expect(dead_code, reason = "these tests do not open the piano roll")]
mod roll;

use egui::{
    Color32, Event, Key, Modifiers, PointerButton, Pos2, Rect, Role, Shape, epaint::TextShape,
    pos2, vec2,
};
use egui_kittest::{
    Harness,
    kittest::{By, Queryable},
};
use ff_ui::App;
use roll::{execute, frame, session};

type Window = Harness<'static, Option<App>>;

fn row_text(ui: &Window, row: Rect) -> impl Iterator<Item = &TextShape> {
    ui.output().shapes.iter().filter_map(move |clipped| {
        let Shape::Text(text) = &clipped.shape else {
            return None;
        };
        row.contains(text.visual_bounding_rect().center())
            .then_some(text)
    })
}

#[test]
fn paints_the_default_id_once_and_keeps_the_full_row_label() {
    let handle = session();
    let mut ui = frame(&handle);
    let row = ui.get_by_label_contains("> t1 ").rect();
    let painted: Vec<_> = row_text(&ui, row).map(|text| text.galley.text()).collect();
    assert_eq!(painted.iter().filter(|&&text| text == "t1").count(), 1);
    assert!(painted.contains(&"init"));

    execute(&handle, "track rename", &["t1", "Bass"]);
    ui.step();
    let row = ui.get_by_label("> t1 Bass  init  0.0 dB  C").rect();
    let x = |label| {
        row_text(&ui, row)
            .find(|text| text.galley.text() == label)
            .expect("visible header text")
            .pos
            .x
    };
    assert!(x("t1") < x("Bass") && x("Bass") < x("M"));
}

#[test]
fn truncates_a_long_name_before_the_flags() {
    let handle = session();
    execute(&handle, "track rename", &["t1", &"A".repeat(40)]);
    let ui = frame(&handle);
    let row = ui.get_by_label_contains("> t1 ").rect();
    let name = row_text(&ui, row)
        .find(|text| text.galley.rows[0].text().ends_with('…'))
        .unwrap();
    assert!(name.galley.rows[0].text().starts_with('A'));
    let mute = row_text(&ui, row)
        .find(|text| text.galley.text() == "M")
        .unwrap();
    assert!(name.visual_bounding_rect().right() < mute.visual_bounding_rect().left());
}

#[test]
fn replaces_only_the_armed_mark_with_a_red_square_while_recording() {
    let handle = session();
    let mut ui = frame(&handle);
    let row = ui.get_by_label_contains("> t1 ").rect();
    let square = |ui: &Window| {
        ui.output().shapes.iter().any(|clipped| {
            matches!(&clipped.shape, Shape::Rect(rect)
                if rect.fill == Color32::from_rgb(255, 95, 87)
                    && rect.rect.size() == vec2(6.0, 6.0)
                    && row.contains_rect(rect.rect))
        })
    };
    execute(&handle, "record", &[]);
    ui.step();
    ui.get_by_label_contains("> t1 ");
    assert!(square(&ui));
    assert!(!row_text(&ui, row).any(|text| text.galley.text() == ">"));

    execute(&handle, "stop", &[]);
    ui.step();
    assert!(!square(&ui));
    assert!(row_text(&ui, row).any(|text| text.galley.text() == ">"));
}

#[test]
fn hints_how_to_add_a_track_and_labels_audio_rows() {
    let handle = session();
    execute(&handle, "track remove", &["t1"]);
    let mut ui = frame(&handle);
    ui.get_by_label("A adds a track");

    execute(&handle, "track add", &["Kick", "--audio"]);
    ui.step();
    assert!(ui.query_by_label("A adds a track").is_none());
    let row = ui.get_by_label_contains("Kick  audio").rect();
    let find = |label| {
        row_text(&ui, row)
            .find(|text| text.galley.text() == label)
            .unwrap()
            .pos
    };
    assert!(find("audio").y > find("Kick").y);
}

fn has_fill(ui: &Window, bounds: Rect, fill: Color32) -> bool {
    ui.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Rect(rect)
            if bounds.contains_rect(rect.rect) && rect.fill == fill)
    })
}

#[test]
fn columns_stay_aligned_when_mute_and_solo_light_up() {
    let handle = session();
    execute(&handle, "track add", &["Bass"]);
    execute(&handle, "track add", &["Lead"]);
    execute(&handle, "track volume", &["t1", "-0.01"]);
    execute(&handle, "track volume", &["t2", "-12.5"]);
    execute(&handle, "track volume", &["t3", "-3"]);
    execute(&handle, "track pan", &["t2", "-0.3"]);
    execute(&handle, "track pan", &["t3", "1"]);
    let mut ui = frame(&handle);
    let columns = |ui: &Window, row, volume, pan| {
        [volume, pan, "M", "S"].map(|label| {
            let text = row_text(ui, row)
                .find(|text| text.galley.text() == label)
                .expect("visible column");
            text.pos.x + text.galley.rect.right()
        })
    };
    let rows = ["t1 ", "t2 ", "t3 "].map(|label| ui.get_by_label_contains(label).rect());
    let positions = |ui: &Window| {
        rows.into_iter()
            .zip([("0.0 dB", "C"), ("-12.5 dB", "30L"), ("-3.0 dB", "100R")])
            .map(|(row, (volume, pan))| columns(ui, row, volume, pan))
            .collect::<Vec<_>>()
    };
    let before = positions(&ui);
    for row in &before[1..] {
        assert!(before[0].iter().zip(row).all(|(a, b)| (a - b).abs() < 0.01));
    }

    let yellow = Color32::from_rgb(255, 214, 10);
    let green = Color32::from_rgb(95, 215, 135);
    let flags = |ui: &Window, verb, color| {
        ["t1", "t2", "t3"]
            .map(|id| has_fill(ui, ui.get_by_label(&format!("{verb} {id}")).rect(), color))
    };
    assert_eq!(flags(&ui, "mute", yellow), [false; 3]);
    assert_eq!(flags(&ui, "solo", green), [false; 3]);
    execute(&handle, "track mute", &["t1"]);
    execute(&handle, "track solo", &["t2"]);
    ui.step();
    assert_eq!(flags(&ui, "mute", yellow), [true, false, false]);
    assert_eq!(flags(&ui, "solo", green), [false, true, false]);
    assert_eq!(before, positions(&ui));

    ui.key_press(Key::X);
    ui.step();
    for (label, color) in [("M", yellow), ("S", green)] {
        assert_eq!(
            ui.query_all_by_label(label)
                .filter(|cell| has_fill(&ui, cell.rect(), color))
                .count(),
            1
        );
    }
}

#[test]
fn dragging_a_header_commits_one_move_at_the_insertion_line() {
    let handle = session();
    execute(&handle, "track add", &["Bass"]);
    let mut ui = frame(&handle);
    let first = ui.get_by_label_contains("t1 ").rect();
    let second = ui.get_by_label_contains("t2 Bass").rect();
    let source = second.center();
    let target = pos2(source.x, first.top() + 4.0);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let depth = handle.status().undo_depth;
    ui.event(Event::PointerMoved(source));
    ui.step();
    ui.event(button(source, true));
    ui.step();
    ui.event(Event::PointerMoved(target));
    ui.step();
    assert_eq!(handle.status().undo_depth, depth);
    assert!(ui.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::LineSegment { points, stroke }
            if (points[0].y - first.top()).abs() < 0.5
                && (points[1].y - first.top()).abs() < 0.5
                && (stroke.width - 2.0).abs() < 0.1)
    }));
    ui.event(button(target, false));
    ui.step();
    assert_eq!(handle.status().undo_depth, depth + 1);
    assert_eq!(handle.snapshot().track("t1").unwrap().name(), "Bass");
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
}

fn primary(ui: &mut Window, pos: Pos2, pressed: bool, modifiers: Modifiers) {
    ui.event(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers,
    });
    ui.step();
}

fn click_at(ui: &mut Window, pos: Pos2, count: usize) {
    ui.event(Event::PointerMoved(pos));
    ui.step();
    for _ in 0..count {
        primary(ui, pos, true, Modifiers::NONE);
        primary(ui, pos, false, Modifiers::NONE);
    }
    ui.step();
}

#[test]
fn sidebar_pills_preview_cancel_commit_reset_and_open_exact_entry_without_reordering() {
    for (label, prefix, preview, fine) in [
        ("Volume t2", "track volume t2", "+6.0 dB", "+1.6 dB"),
        ("Pan t2", "track pan t2", "80R", "16R"),
        ("Volume r1", "return volume r1", "+6.0 dB", "+1.6 dB"),
        ("Pan r1", "return pan r1", "80R", "16R"),
        ("Volume master", "master volume", "+6.0 dB", "+1.6 dB"),
    ] {
        let handle = session();
        execute(&handle, "track add", &["Bass"]);
        execute(&handle, "return add", &["Room"]);
        execute(&handle, "return volume", &["r1", "0"]);
        let mut ui = frame(&handle);
        let depth = handle.status().undo_depth;
        let pill = |ui: &Window| ui.get(By::new().role(Role::Slider).label(label)).rect();
        let drag = |ui: &mut Window, modifiers| {
            let from = pill(ui).center();
            let to = from - vec2(0.0, 64.0);
            ui.event(Event::ModifiersChanged(modifiers));
            ui.event(Event::PointerMoved(from));
            ui.step();
            primary(ui, from, true, modifiers);
            ui.event(Event::PointerMoved(to));
            ui.step();
            to
        };
        let to = drag(&mut ui, Modifiers::NONE);
        assert!(row_text(&ui, pill(&ui)).any(|shape| shape.galley.text() == preview));
        assert_eq!(handle.status().undo_depth, depth, "{label}");
        ui.key_press(Key::Escape);
        ui.step();
        primary(&mut ui, to, false, Modifiers::NONE);
        assert_eq!(handle.status().undo_depth, depth, "{label}");

        let to = drag(&mut ui, Modifiers::SHIFT);
        assert!(row_text(&ui, pill(&ui)).any(|shape| shape.galley.text() == fine));
        primary(&mut ui, to, false, Modifiers::SHIFT);
        ui.event(Event::ModifiersChanged(Modifiers::NONE));
        ui.step();
        assert_eq!(handle.status().undo_depth, depth + 1, "{label}");
        assert_eq!(handle.snapshot().tracks()[1].id(), "t2");
        assert_eq!(handle.status().armed.as_deref(), Some("t1"));

        let pos = pill(&ui).center();
        click_at(&mut ui, pos, 2);
        assert_eq!(handle.status().undo_depth, depth + 2, "{label}");
        assert!(ui.query(By::new().role(Role::TextInput)).is_none());
        assert!(row_text(&ui, pill(&ui)).any(|shape| {
            shape.galley.text()
                == if label.starts_with("Pan") {
                    "C"
                } else {
                    "0.0 dB"
                }
        }));

        click_at(&mut ui, pos, 1);
        ui.get(
            By::new()
                .role(Role::TextInput)
                .value(&format!("{prefix} 0")),
        );
        assert_eq!(handle.status().undo_depth, depth + 2, "{label}");
    }
}

#[test]
fn double_clicking_a_track_or_return_name_opens_rename() {
    let handle = session();
    execute(&handle, "track add", &["Bass"]);
    execute(&handle, "return add", &["Room"]);
    for (title, prefix) in [
        ("Bass", "track rename t2 "),
        ("r1 Room", "return rename r1 "),
    ] {
        let mut ui = frame(&handle);
        let row = ui.get_by_label_contains(title).rect();
        let name = row_text(&ui, row)
            .find(|text| text.galley.text() == title)
            .unwrap();
        let pos = name.visual_bounding_rect().center();
        click_at(&mut ui, pos, 2);
        ui.get(By::new().role(Role::TextInput).value(prefix));
    }
}

#[test]
fn flag_clicks_each_make_one_edit_without_arming_the_row() {
    let handle = session();
    execute(&handle, "track add", &["Bass"]);
    let mut ui = frame(&handle);
    let depth = handle.status().undo_depth;

    ui.get_by_label("mute t2").click();
    ui.step();
    assert!(handle.snapshot().tracks()[1].muted());
    assert_eq!(handle.status().undo_depth, depth + 1);
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));

    ui.get_by_label("solo t2").click();
    ui.step();
    assert!(handle.snapshot().tracks()[1].soloed());
    assert_eq!(handle.status().undo_depth, depth + 2);
    assert_eq!(handle.status().armed.as_deref(), Some("t1"));

    ui.get_by_label_contains("t2 Bass").click();
    ui.step();
    assert_eq!(handle.status().armed.as_deref(), Some("t2"));
    assert_eq!(handle.status().undo_depth, depth + 2);
}
