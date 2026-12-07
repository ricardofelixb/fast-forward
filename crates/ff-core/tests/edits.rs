//! Editing tracks, notes and the playback loop.

use ff_core::{Command, Document, Project};
use serde_json::json;

fn fixture() -> Document {
    let mut doc = Document::new(Project::new("song"));
    for (name, args) in [
        ("track add", vec!["lead"]),
        ("track add", vec!["bass"]),
        ("note add", vec!["t1", "C4", "0", "1"]),
        ("note add", vec!["t2", "G2", "1", "1"]),
        ("note add", vec!["t1", "E4", "2", "1"]),
    ] {
        doc.execute(Command::parse_text(name, &args).expect("valid fixture"))
            .expect("fixture edit applies");
    }
    doc
}

#[test]
fn kits_validate_edits_and_protect_unused_pad_targets() {
    let mut doc = fixture();
    let edit = |name, args: &[&str]| Command::parse_text(name, args).unwrap();
    doc.execute(edit("patch new", &["sampled-kick"])).unwrap();
    doc.execute(edit("kit new", &["beats"])).unwrap();
    for note in ["43", "42", "41", "40", "39", "38", "37", "36"] {
        doc.execute(edit("kit pad set", &["beats", note, "sampled-kick"]))
            .unwrap();
    }
    let before = doc.project().clone();
    let pads = before.kits()[0].pads();
    assert_eq!(
        pads.iter().map(|pad| pad.note.midi()).collect::<Vec<_>>(),
        (36..=43).collect::<Vec<_>>()
    );
    assert_eq!(
        (&*pads[0].label, pads[0].pitch.midi()),
        ("sampled-kick", 60)
    );
    for (name, args, expected) in [
        (
            "patch remove",
            &["sampled-kick"][..],
            "kit \"beats\" pad 36",
        ),
        (
            "kit pad set",
            &["beats", "44", "sampled-kick"],
            "at most 8 pads",
        ),
        (
            "kit pad set",
            &["beats", "36", "sampled-kick", "--label", ""],
            "label must have 1 to 32 characters",
        ),
        ("kit pad set", &["beats", "36", "beats"], "not a patch"),
        ("kit pad remove", &["beats", "44"], "44"),
        ("kit new", &["copy", "--from", "init"], "not a kit"),
        ("kit new", &["init"], "already exists"),
    ] {
        let error = doc.execute(edit(name, args)).unwrap_err();
        assert!(error.message().contains(expected), "{error}");
        assert_eq!(doc.project(), &before);
    }
    doc.execute(edit("patch rename", &["sampled-kick", "hit"]))
        .unwrap();
    assert!(
        doc.project().kits()[0]
            .pads()
            .iter()
            .all(|pad| pad.patch == "hit")
    );
}

#[test]
fn track_edits_and_loop_settings() {
    let mut doc = fixture();
    for (name, args) in [
        ("track rename", vec!["t1", "synth lead"]),
        ("track volume", vec!["t1", "-60"]),
        ("track mute", vec!["t1", "on"]),
        ("loop set", vec!["0.5", "4"]),
        ("loop on", vec![]),
        ("track remove", vec!["t2"]),
    ] {
        doc.execute(Command::parse_text(name, &args).unwrap())
            .unwrap();
    }
    let tracks = doc.project().tracks();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].name(), "synth lead");
    assert_eq!(tracks[0].volume_db(), -60.0);
    assert!(tracks[0].muted());
    let region = doc.project().loop_region();
    assert!(region.enabled());
    assert_eq!(region.start().beats(), 0.5);
    assert_eq!(region.end().beats(), 4.0);
    doc.execute(Command::parse_text("track mute", &["t1"]).unwrap())
        .unwrap();
    doc.execute(Command::parse_text("loop off", &[]).unwrap())
        .unwrap();
    assert!(!doc.project().tracks()[0].muted());
    assert!(!doc.project().loop_region().enabled());
}

#[test]
fn note_ids_span_tracks_and_ranges_filter_by_start() {
    let mut doc = fixture();
    let set = Command::parse_text(
        "note set",
        &[
            "n3", "--pitch", "D4", "--start", "0", "--length", "0.5", "--vel", "127",
        ],
    )
    .unwrap();
    doc.execute(set).unwrap();
    let notes = doc.project().tracks()[0].notes();
    assert_eq!(notes[1].id(), "n3");
    assert_eq!(notes[1].pitch().midi(), 62);
    assert_eq!(notes[1].length().beats(), 0.5);
    assert_eq!(notes[1].vel(), 127);
    let remove = Command::parse_text("note remove", &["n1", "n2"]).unwrap();
    doc.execute(remove).unwrap();
    assert_eq!(
        doc.project().tracks()[1].notes(),
        Vec::<&ff_core::Note>::new()
    );
    doc.execute(Command::parse_text("note clear", &["t1", "--from", "0.5", "--to", "2"]).unwrap())
        .unwrap();
    assert_eq!(doc.project().tracks()[0].notes().len(), 1);
    doc.execute(Command::parse_text("note clear", &["t1", "--to", "0.5"]).unwrap())
        .unwrap();
    assert_eq!(
        doc.project().tracks()[0].notes(),
        Vec::<&ff_core::Note>::new()
    );
}

#[test]
fn invalid_args_agree_and_failed_edits_are_atomic() {
    for (name, args, wire, expected) in [
        (
            "track volume",
            vec!["t1", "9"],
            json!({"track":"t1","db":9}),
            "volume must be between -60 and 6 dB",
        ),
        (
            "loop set",
            vec!["4", "4"],
            json!({"start":4,"end":4}),
            "end must be after start",
        ),
        ("note set", vec!["n1"], json!({"note":"n1"}), "at least one"),
        (
            "note clear",
            vec!["t1", "--from", "2", "--to", "1"],
            json!({"track":"t1","from":2,"to":1}),
            "to must be after from",
        ),
    ] {
        let text = Command::parse_text(name, &args).unwrap_err();
        let wire = Command::parse_wire(json!({"cmd":name,"args":wire})).unwrap_err();
        assert!(text.message().contains(expected), "{text}");
        assert_eq!(text.message(), wire.message());
        assert_eq!(text.code(), wire.code());
    }
    let mut doc = fixture();
    let before = serde_json::to_value(doc.project()).unwrap();
    for (name, args, code) in [
        ("note remove", vec!["n1", "n99"], "unknown_note"),
        ("note remove", vec!["n1", "n1"], "invalid_argument"),
        ("note set", vec!["n99", "--vel", "90"], "unknown_note"),
        ("track remove", vec!["t9"], "unknown_track"),
    ] {
        let cmd = Command::parse_text(name, &args).unwrap();
        assert_eq!(doc.execute(cmd).unwrap_err().code(), code);
        assert_eq!(serde_json::to_value(doc.project()).unwrap(), before);
    }
}
