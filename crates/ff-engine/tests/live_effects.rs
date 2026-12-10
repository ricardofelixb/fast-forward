//! Device-free playback of hosted track inserts.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;
#[path = "support/plugin.rs"]
mod plugin;

use ff_core::{Command, Document, Project};
use ff_engine::live::TransportCommand;

const RATE: u32 = 48_000;
const ECHO: usize = 4_800;

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn song() -> Document {
    let mut doc = Document::new(Project::new("CLAP echo"));
    for (name, args) in [
        ("master limiter", &["off"][..]),
        ("patch new", &["gate"]),
        ("cable add", &["gate", "note.vel", "out.in"]),
        ("track add", &["keys", "--patch", "gate"]),
        ("note add", &["t1", "C4", "0", "0.01"]),
    ] {
        edit(&mut doc, name, args);
    }
    doc
}

#[test]
fn an_insert_added_live_keeps_echoing_after_stop() {
    if !plugin::in_fixture("an_insert_added_live_keeps_echoing_after_stop") {
        return;
    }
    let mut doc = song();
    let (mut live, mut input) = engine::new(doc.project(), RATE);
    edit(
        &mut doc,
        "track insert add",
        &["t1", "clap", "--plugin", "ff.effect"],
    );
    input.update(doc.project());
    input.transport(TransportCommand::Play);
    live.process(&mut [0.0; 512 * 2]);
    input.transport(TransportCommand::Stop);
    let mut tail = vec![0.0; 3 * ECHO * 2];
    live.process(&mut tail);
    assert!(!input.status().playing);
    let first = tail.iter().position(|sample| *sample > 0.05).unwrap();
    assert!((ECHO * 2 - 1024..ECHO * 2).contains(&first));
    let sample = tail[first];
    for (echo, gain) in [(1, 0.5), (2, 0.25)] {
        assert_eq!(
            tail[first + echo * ECHO * 2].to_bits(),
            (sample * gain).to_bits()
        );
    }
}
