//! The patch panel reads the selected track and its live patch from the session.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;

use egui::Key;
use egui_kittest::kittest::Queryable;
use patch::{execute, frame, press, session};

#[test]
fn panel_lists_the_catalog_and_follows_external_edits_and_track_changes() {
    let handle = session();
    execute(&handle, "patch new", &["pad", "--from", "init"]);
    execute(&handle, "track patch", &["t1", "pad"]);
    execute(
        &handle,
        "cable add",
        &["pad", "note.vel", "filter1.cutoff", "--amount", "12"],
    );
    execute(&handle, "track add", &[]);
    let mut ui = frame(&handle);
    assert!(ui.query_by_label("CABLES").is_none());
    press(&mut ui, Key::I);
    ui.get_by_label("pad");
    for label in [
        "osc1 osc",
        "wave: saw",
        "octave: 0 octaves",
        "semi: 0 semitones",
        "detune: 0 ct",
        "level: 1",
        "pitch: modulation only",
        "filter1 filter",
        "mode: lowpass",
        "cutoff: 20000 Hz",
        "resonance: 0.1",
        "keytrack: 0",
        "env1 env",
        "attack: 0.005 s",
        "decay: 0.1 s",
        "sustain: 0.7",
        "release: 0.15 s",
        "velocity: 1",
        "amp1 amp",
        "gain: 0.9",
        "CABLES",
        "osc1.out → filter1.in",
        "filter1.out → amp1.in",
        "env1.out → amp1.cv",
        "amp1.out → out.in",
        "note.vel → filter1.cutoff × 12 semitones",
    ] {
        ui.get_by_label_contains(label);
    }

    execute(
        &handle.clone(),
        "block set",
        &["pad", "filter1.cutoff", "2000"],
    );
    ui.step();
    ui.get_by_label_contains("cutoff: 2000 Hz");
    press(&mut ui, Key::ArrowDown);
    ui.get_by_label("init (factory)");
    ui.get_by_label_contains("cutoff: 20000 Hz");
    press(&mut ui, Key::I);
    assert!(ui.query_by_label("CABLES").is_none());
}
