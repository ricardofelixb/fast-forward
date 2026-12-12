//! Project value types.

use ff_core::{Command, Document, Pitch, Project, Ticks};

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
    assert_eq!(project.tracks(), []);
    let region = project.loop_region();
    assert!(!region.enabled());
    assert_eq!(region.start().beats(), 0.0);
    assert_eq!(region.end().beats(), 16.0);
}

#[test]
fn ids_are_allocated_in_separate_project_wide_sequences() {
    let mut doc = Document::new(Project::new("song"));
    for track in ["t1", "t2"] {
        doc.execute(Command::TrackAdd {
            name: None,
            patch: None,
            audio: false,
            position: None,
        })
        .unwrap();
        doc.execute(Command::NoteAdd {
            track: track.into(),
            pitch: "C4".parse().unwrap(),
            start: "0".parse().unwrap(),
            length: "1".parse().unwrap(),
            vel: 100,
        })
        .unwrap();
    }
    let tracks = doc.project().tracks();
    assert_eq!(tracks[0].id(), "t1");
    assert_eq!(tracks[1].id(), "t2");
    assert_eq!(tracks[0].notes()[0].id(), "n1");
    assert_eq!(tracks[1].notes()[0].id(), "n2");
}
