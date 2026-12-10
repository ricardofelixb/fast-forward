//! Keyboard search owns text events without editing or previewing a track.
#![forbid(unsafe_code)]

#[path = "fixtures/home.rs"]
mod home;
#[path = "fixtures/patch.rs"]
mod patch;

use egui::{Event, Key, Modifiers, PointerButton, Role};
use egui_kittest::{
    Harness,
    kittest::{By, Queryable},
};
use patch::{execute, frame, press, session};

fn type_key(ui: &mut Harness<'_>, key: Key, text: &str) {
    // egui-winit sends the key and its text in the same frame.
    ui.input_mut().events.extend([
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        },
        Event::Text(text.into()),
    ]);
}

home::test_in_temporary_home!(typing_keeps_shortcuts_in_the_field_until_enter_moves_to_results {
    let handle = session();
    execute(&handle, "patch new", &["bjk-pad"]);
    let before = handle.status();
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    for (key, text) in [
        (Key::Slash, "/"),
        (Key::B, "b"),
        (Key::J, "j"),
        (Key::K, "k"),
        (Key::Space, " "),
        (Key::Q, "q"),
    ] {
        type_key(&mut ui, key, text);
    }
    ui.step();
    ui.get(By::new().role(Role::TextInput).value("bjk q"));
    ui.get_by_label("No matching sounds");
    assert!(!handle.status().transport.playing);
    assert!(!handle.is_quitting());

    press(&mut ui, Key::Backspace);
    ui.get(By::new().role(Role::TextInput).value("bjk "));
    ui.get_by_label_contains(">   bjk-pad");
    press(&mut ui, Key::Enter);
    ui.get_by_label_contains(">   bjk-pad");
    assert!(ui.query_by_label_contains("Playing ").is_none());
    assert_eq!(handle.status().revision, before.revision);
    assert_eq!(handle.status().undo_depth, before.undo_depth);
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("init"));

    press(&mut ui, Key::Enter);
    assert!(ui.query_by_label_contains("Instrument  t1").is_none());
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("bjk-pad"));
    assert_eq!(handle.status().undo_depth, before.undo_depth + 1);
});

home::test_in_temporary_home!(shifted_slash_focuses_search_without_inserting_text {
    let handle = session();
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    assert!(!search_field(&ui, "").is_focused());
    ui.input_mut().events.extend([
        Event::Key {
            key: Key::Slash,
            physical_key: Some(Key::Num7),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        },
        Event::Text("/".into()),
    ]);
    ui.step();
    assert!(search_field(&ui, "").is_focused());
});

fn search_field<'h>(ui: &'h Harness<'_>, value: &'h str) -> egui_kittest::Node<'h> {
    ui.get(By::new().role(Role::TextInput).value(value))
}

fn focus_search(ui: &mut Harness<'_>) {
    ui.key_press_modifiers(Modifiers::CTRL, Key::F);
    ui.step();
}

fn paste(ui: &mut Harness<'_>, text: &str) {
    ui.event(Event::Paste(text.into()));
    ui.step();
}

home::test_in_temporary_home!(kit_catalog_picker_hears_and_assigns_the_selected_identity_in_one_edit {
    let handle = session();
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../ff-core/tests/fixtures/kit-catalog.ffp"
    );
    execute(&handle, "open", &[fixture, "--discard"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::I);
    for (query, keys, id, message, kit_heading) in [
        (
            "drums pads",
            &[Key::Home][..],
            "factory:drums",
            "Playing factory:drums.",
            Some("drums (factory kit)"),
        ),
        (
            "drums",
            &[Key::End, Key::ArrowUp],
            "drums",
            "Playing drums at C4.",
            None,
        ),
        (
            "init",
            &[Key::Home],
            "factory:init",
            "Playing factory:init at C4.",
            None,
        ),
        (
            "init",
            &[Key::End],
            "init",
            "Playing init.",
            Some("init (project kit)"),
        ),
    ] {
        let before = handle.status();
        press(&mut ui, Key::B);
        focus_search(&mut ui);
        paste(&mut ui, query);
        press(&mut ui, Key::Enter);
        for &key in keys {
            press(&mut ui, key);
        }
        press(&mut ui, Key::Space);
        ui.get_by_label(message);
        assert_eq!(handle.status(), before);
        press(&mut ui, Key::Enter);
        assert_eq!(handle.snapshot().tracks()[0].patch(), Some(id));
        assert_eq!(handle.status().undo_depth, before.undo_depth + 1);
        if let Some(heading) = kit_heading {
            ui.get_by_label(heading);
            ui.get_by_label("PADS · RECEIVE");
            assert!(ui.query_by_label("CABLES").is_none());
        } else {
            assert!(ui.query_by_label("PADS · RECEIVE").is_none());
        }
        execute(&handle, "undo", &[]);
        ui.run();
        assert_eq!(handle.snapshot().tracks()[0].patch(), Some("factory:lead"));
        assert_eq!(handle.status().undo_depth, before.undo_depth);
    }
});

home::test_in_temporary_home!(search_keeps_text_focus_when_the_window_loses_and_regains_focus {
    let handle = session();
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    focus_search(&mut ui);
    assert!(search_field(&ui, "").is_focused());
    ui.input_mut().focused = false;
    ui.event(Event::WindowFocused(false));
    ui.step();
    ui.input_mut().focused = true;
    ui.input_mut().events.push(Event::WindowFocused(true));
    type_key(&mut ui, Key::B, "b");
    ui.step();
    assert!(search_field(&ui, "b").is_focused());
});

home::test_in_temporary_home!(search_intersects_words_in_the_current_category_and_keeps_a_matching_id {
    let handle = session();
    for name in ["glow-pad", "glow-lead", "dust-pad", "glow-pad-2"] {
        execute(&handle, "patch new", &[name]);
    }
    let before = handle.status();
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    assert!(!search_field(&ui, "").is_focused());
    ui.get_by_label("Project").click();
    ui.run();
    press(&mut ui, Key::End);
    ui.get_by_label_contains(">   glow-pad-2");
    let preview = "Playing glow-pad-2 at C4.";
    ui.get_by_label(preview);

    focus_search(&mut ui);
    assert!(search_field(&ui, "").is_focused());
    paste(&mut ui, "  \t ");
    ui.get_by_label_contains(">   glow-pad-2");
    ui.get_by_label_contains("    glow-lead");
    ui.get_by_label_contains("    dust-pad");
    paste(&mut ui, "gLoW PaD");
    assert!(search_field(&ui, "  \t gLoW PaD").is_focused());
    ui.get_by_label_contains(">   glow-pad-2");
    ui.get_by_label_contains("    glow-pad ");
    assert!(ui.query_by_label_contains("glow-lead").is_none());
    assert!(ui.query_by_label_contains("dust-pad").is_none());
    assert!(ui.query_by_label_contains("pad  factory").is_none());

    press(&mut ui, Key::ArrowDown);
    assert!(!search_field(&ui, "  \t gLoW PaD").is_focused());
    ui.get_by_label_contains(">   glow-pad-2");
    assert_eq!(handle.status().undo_depth, before.undo_depth);
    press(&mut ui, Key::Escape);
    assert!(!search_field(&ui, "").is_focused());
    let mut y = f32::NEG_INFINITY;
    for label in [
        "    glow-pad ",
        "    glow-lead ",
        "    dust-pad ",
        ">   glow-pad-2",
    ] {
        let next = ui.get_by_label_contains(label).rect().top();
        assert!(next > y, "{label} is out of scoped order");
        y = next;
    }
    ui.get_by_label(preview);
    press(&mut ui, Key::Escape);
    assert!(ui.query(By::new().role(Role::TextInput)).is_none());
    assert_eq!(handle.status().revision, before.revision);
});

home::test_in_temporary_home!(a_filtered_out_row_cannot_be_previewed_or_chosen_and_escape_recovers {
    let handle = session();
    for name in ["first", "second", "former"] {
        execute(&handle, "patch new", &[name]);
    }
    execute(&handle, "track patch", &["t1", "former"]);
    let before = handle.status();
    let mut ui = frame(&handle);
    press(&mut ui, Key::B);
    ui.get_by_label("Project").click();
    ui.run();
    let previous_row = ui.get_by_label_contains("> * former").rect().center();
    focus_search(&mut ui);
    paste(&mut ui, "s");
    ui.get_by_label_contains(">   first ");
    ui.get_by_label_contains("    second");
    assert!(ui.query_by_label_contains("* former").is_none());
    paste(&mut ui, "x");
    ui.get_by_label("No matching sounds");
    press(&mut ui, Key::Enter);
    assert!(!search_field(&ui, "sx").is_focused());
    for key in [Key::Enter, Key::Space] {
        press(&mut ui, key);
        ui.get_by_label("No matching sounds");
    }
    for pressed in [true, false] {
        ui.event(Event::PointerButton {
            pos: previous_row,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    ui.run();
    ui.get_by_label("No matching sounds");
    assert!(ui.query_by_label_contains("Playing ").is_none());
    assert!(!handle.status().transport.playing);
    assert_eq!(handle.snapshot().tracks()[0].patch(), Some("former"));
    assert_eq!(handle.status().revision, before.revision);
    assert_eq!(handle.status().undo_depth, before.undo_depth);

    focus_search(&mut ui);
    press(&mut ui, Key::Escape);
    assert!(!search_field(&ui, "").is_focused());
    ui.get_by_label_contains(">   first ");
    ui.get_by_label_contains("  * former");
    focus_search(&mut ui);
    press(&mut ui, Key::Escape);
    assert!(ui.query(By::new().role(Role::TextInput)).is_none());
});
