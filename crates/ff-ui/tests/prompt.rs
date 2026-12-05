//! The command prompt shares the session and keeps unsuccessful input editable.
#![forbid(unsafe_code)]

use egui::{Event, Key, Role};
use egui_kittest::{
    Harness,
    kittest::{By, Queryable},
};
use ff_core::{Command, registry};
use ff_engine::{Request, Session, audio::AudioOptions};
use ff_ui::{App, UiOptions};

fn parse(line: &str) -> anyhow::Result<Request> {
    let words: Vec<_> = line.split_whitespace().collect();
    let spec = registry()
        .iter()
        .find(|spec| {
            let (group, leaf) = spec.parts();
            if group.is_empty() {
                words.first() == Some(&leaf)
            } else {
                words.starts_with(&[group, leaf])
            }
        })
        .ok_or_else(|| anyhow::anyhow!("not a command"))?;
    let count = if spec.parts().0.is_empty() { 1 } else { 2 };
    Ok(Command::parse_text(spec.name, &words[count..])?.into())
}

#[test]
fn prompt_executes_one_undoable_edit_and_keeps_errors() {
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let before = handle.snapshot().tempo();
    let mut app = None;
    let mut harness = Harness::new_ui(|ui| {
        app.get_or_insert_with(|| {
            App::new(ui.ctx(), handle.clone(), UiOptions { parse_line: parse })
        })
        .show(ui);
    });
    harness.event(Event::Text(":".into()));
    harness.step();
    harness.event(Event::Text("tempo set 9000".into()));
    harness.key_press(Key::Enter);
    harness.step();
    harness.get(By::new().role(Role::TextInput).value("tempo set 9000"));
    harness.get_by_label_contains("tempo must be from 20 to 400 BPM");
    assert_eq!(handle.status().undo_depth, 0);
    harness.key_press(Key::Escape);
    harness.step();
    harness.event(Event::Text(":".into()));
    harness.step();
    harness.event(Event::Text("tempo set 90".into()));
    harness.key_press(Key::Enter);
    harness.step();
    assert!((handle.snapshot().tempo() - 90.0).abs() < f64::EPSILON);
    assert_eq!(handle.status().undo_depth, 1);
    handle.execute(Command::Undo.into()).result.unwrap();
    assert!((handle.snapshot().tempo() - before).abs() < f64::EPSILON);

    harness.event(Event::Text(":".into()));
    harness.step();
    harness.key_press(Key::ArrowUp);
    harness.step();
    harness.get(By::new().role(Role::TextInput).value("tempo set 90"));
    harness.key_press(Key::ArrowDown);
    harness.step();
    harness.event(Event::Text("-p x.ffp state".into()));
    harness.key_press(Key::Enter);
    harness.step();
    harness.get(By::new().role(Role::TextInput).value("-p x.ffp state"));
    harness.get_by_label_contains("-p is not available in the window prompt");
    harness.key_press(Key::Escape);
    harness.step();
    harness.key_press(Key::Colon);
    harness.step();
    harness.event(Event::Text("state".into()));
    harness.key_press(Key::Enter);
    harness.step();
    harness.get_by_label("Command output");
    harness.key_press(Key::Escape);
    harness.step();
    assert!(harness.query_by_label("Command output").is_none());
}
