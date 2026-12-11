//! Song scale persistence, pitch classes and edits.
#![forbid(unsafe_code)]

use std::fs;

use ff_core::{Command, Document, Mode, Project, Root, Round, Scale};
use serde_json::json;

#[test]
fn roots_round_trip_as_spelled_and_compare_by_pitch_class() {
    for (spelling, pitch_class) in [
        ("C", 0),
        ("C#", 1),
        ("Db", 1),
        ("D", 2),
        ("D#", 3),
        ("Eb", 3),
        ("E", 4),
        ("F", 5),
        ("F#", 6),
        ("Gb", 6),
        ("G", 7),
        ("G#", 8),
        ("Ab", 8),
        ("A", 9),
        ("A#", 10),
        ("Bb", 10),
        ("B", 11),
    ] {
        let root: Root = spelling.parse().unwrap();
        assert_eq!(root.pitch_class(), pitch_class);
        assert_eq!(serde_json::to_value(root).unwrap(), spelling);
    }
    assert_eq!("Db".parse::<Root>().unwrap(), Root::CSharp);
}

#[test]
fn modes_have_fixed_intervals_and_short_labels() {
    for (mode, short, intervals) in [
        ("major", "maj", &[0, 2, 4, 5, 7, 9, 11][..]),
        ("minor", "min", &[0, 2, 3, 5, 7, 8, 10][..]),
        ("harmonic-minor", "hmin", &[0, 2, 3, 5, 7, 8, 11][..]),
        ("melodic-minor", "mmin", &[0, 2, 3, 5, 7, 9, 11][..]),
        ("dorian", "dor", &[0, 2, 3, 5, 7, 9, 10][..]),
        ("phrygian", "phr", &[0, 1, 3, 5, 7, 8, 10][..]),
        ("lydian", "lyd", &[0, 2, 4, 6, 7, 9, 11][..]),
        ("mixolydian", "mix", &[0, 2, 4, 5, 7, 9, 10][..]),
        ("locrian", "loc", &[0, 1, 3, 5, 6, 8, 10][..]),
        ("major-pentatonic", "pmaj", &[0, 2, 4, 7, 9][..]),
        ("minor-pentatonic", "pmin", &[0, 3, 5, 7, 10][..]),
        ("blues", "blues", &[0, 3, 5, 6, 7, 10][..]),
    ] {
        let mode: Mode = mode.parse().unwrap();
        assert_eq!(mode.short(), short);
        let scale = Scale {
            root: Root::C,
            mode,
        };
        let actual: Vec<_> = (0..12)
            .filter(|&pc| scale.pitch_classes().contains(pc))
            .collect();
        assert_eq!(actual, intervals);
    }
}

#[test]
fn membership_wraps_by_octave_and_reference_uses_parent_modes() {
    for (root, mode, reference, included, excluded) in [
        (Root::D, Mode::Minor, Mode::Minor, 62, 61),
        (Root::A, Mode::MinorPentatonic, Mode::Minor, 72, 70),
        (Root::C, Mode::MajorPentatonic, Mode::Major, 64, 65),
        (Root::A, Mode::Blues, Mode::Minor, 75, 70),
    ] {
        let scale = Scale { root, mode };
        assert!(scale.contains(included));
        assert!(scale.contains(included + 12));
        assert!(!scale.contains(excluded));
        assert_eq!(
            scale.reference(),
            Scale {
                root,
                mode: reference
            }
            .pitch_classes()
        );
    }
}

#[test]
fn snapping_uses_distance_first_then_the_requested_tie_direction() {
    let major = Scale {
        root: Root::C,
        mode: Mode::Major,
    };
    for pitch in [61, 63, 66, 68, 70] {
        assert_eq!(major.snap(pitch, Round::Down), pitch - 1);
        assert_eq!(major.snap(pitch, Round::Up), pitch + 1);
    }
    let harmonic = Scale {
        root: Root::A,
        mode: Mode::HarmonicMinor,
    };
    let pentatonic = Scale {
        root: Root::C,
        mode: Mode::MinorPentatonic,
    };
    let edges = Scale {
        root: Root::D,
        mode: Mode::MajorPentatonic,
    };
    // E sits halfway between E-flat and F in C minor pentatonic.
    assert_eq!(pentatonic.snap(64, Round::Down), 63);
    assert_eq!(pentatonic.snap(64, Round::Up), 65);
    for round in [Round::Down, Round::Up] {
        assert_eq!(major.snap(60, round), 60);
        assert_eq!(harmonic.snap(67, round), 68);
        assert_eq!(pentatonic.snap(62, round), 63);
        assert_eq!(pentatonic.snap(61, round), 60);
        assert_eq!(edges.snap(0, round), 2);
        assert_eq!(edges.snap(127, round), 126);
    }
}

#[test]
fn scale_json_round_trips_and_names_invalid_fields() {
    let input = json!({"root": "Eb", "mode": "harmonic-minor"});
    let scale: Scale = serde_json::from_value(input.clone()).unwrap();
    assert_eq!(serde_json::to_value(scale).unwrap(), input);
    for (field, invalid) in [("root", "E#"), ("mode", "chromatic")] {
        let mut input = input.clone();
        input[field] = json!(invalid);
        let error = serde_json::from_value::<Scale>(input)
            .unwrap_err()
            .to_string();
        assert!(error.contains(field) && error.contains(invalid), "{error}");
        let args = if field == "root" {
            [invalid, "major"]
        } else {
            ["Eb", invalid]
        };
        let error = Command::parse_text("scale set", &args).unwrap_err();
        assert_eq!(error.code(), "invalid_argument");
        assert!(
            error
                .message()
                .starts_with(&format!("invalid {field}: expected one of "))
        );
    }
}

#[test]
fn a_v2_project_without_a_scale_saves_byte_identically() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    Project::new("scale").save(&path).unwrap();
    let before = fs::read(&path).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&before).unwrap();
    assert_eq!(json["format_version"], 2);
    assert!(json.get("scale").is_none());
    let project = Project::load(&path).unwrap();
    assert!(project.scale().is_none());
    project.save(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn clearing_a_scale_is_undoable_but_clearing_an_empty_scale_is_not() {
    let mut doc = Document::new(Project::new("scale"));
    doc.execute(Command::parse_text("scale set", &["D", "minor"]).unwrap())
        .unwrap();
    let scale = doc.project().scale().copied();
    let clear = || Command::parse_text("scale clear", &[]).unwrap();
    assert_eq!(
        serde_json::to_value(doc.execute(clear()).unwrap()).unwrap(),
        json!({"scale": null})
    );
    let error = doc.execute(clear()).unwrap_err();
    assert_eq!(error.code(), "no_scale");
    assert_eq!(error.message(), "The song has no scale.");
    assert_eq!(error.hint(), "fast-forward scale set D minor");
    assert_eq!(doc.history_depths(), (2, 0));
    doc.undo().unwrap();
    assert_eq!(doc.project().scale().copied(), scale);
}

#[test]
fn setting_the_scale_is_one_undo_step() {
    let mut doc = Document::new(Project::new("scale"));
    let command = Command::parse_text("scale set", &["D", "minor"]).unwrap();
    doc.execute(command).unwrap();
    let set = serde_json::to_value(doc.project()).unwrap();
    assert_eq!(
        set["scale"],
        serde_json::json!({"root": "D", "mode": "minor"})
    );
    assert_eq!(doc.history_depths(), (1, 0));
    doc.undo().unwrap();
    assert!(
        serde_json::to_value(doc.project())
            .unwrap()
            .get("scale")
            .is_none()
    );
}
