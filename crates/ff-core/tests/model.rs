//! Project value types.

use ff_core::{Pitch, Project, Ticks};

#[test]
fn pitch_accepts_names_and_midi_numbers() {
    for (name, midi) in [("C4", 60), ("F#3", 54), ("Bb2", 46), ("0", 0), ("127", 127)] {
        assert_eq!(name.parse::<Pitch>().unwrap().midi(), midi);
    }
    for invalid in ["H9", "128", "C-2", "C#999999999999999"] {
        assert!(invalid.parse::<Pitch>().is_err(), "{invalid}");
    }
}

#[test]
fn beats_round_to_ticks() {
    assert_eq!("0.5006".parse::<Ticks>().unwrap().beats(), 481.0 / 960.0);
    assert_eq!("-0.0006".parse::<Ticks>().unwrap().beats(), -1.0 / 960.0);
    assert!("inf".parse::<Ticks>().is_err());
}

#[test]
fn new_project_defaults() {
    let project = Project::new("song");
    assert_eq!(project.name(), "song");
    assert_eq!(project.tempo(), 120.0);
    assert!(project.tracks().is_empty());
    let region = project.loop_region();
    assert!(!region.enabled());
    assert_eq!(region.start().beats(), 0.0);
    assert_eq!(region.end().beats(), 16.0);
}
