//! Portable input assignments are ordinary project edits.

use std::{fs, path::Path};

use ff_core::{Command, Document, Project};
use serde_json::{Value, json};

fn command(name: &str, args: &[&str]) -> Command {
    Command::parse_text(name, args).expect("fixture command parses")
}

fn fixture() -> Document {
    let mut doc = Document::new(Project::new("portable"));
    for args in [&["keys"][..], &["voice", "--audio"]] {
        doc.execute(command("track add", args))
            .expect("fixture track can be added");
    }
    doc
}

fn read_file(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("project file exists"))
        .expect("saved project is JSON")
}

#[test]
fn channel_edit_round_trips_and_off_omits_the_only_new_field() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("portable.ffp");
    let mut doc = fixture();
    doc.project().save(&file).unwrap();
    let legacy = read_file(&file);
    assert_eq!(Project::load(&file).unwrap(), *doc.project());
    for (i, id, channel) in [(0, "t1", "1"), (1, "t2", "65535")] {
        assert!(legacy["tracks"][i].get("input_channel").is_none());
        doc.execute(command("track input", &[id, channel])).unwrap();
    }
    doc.project().save(&file).unwrap();
    let mut expected = legacy;
    expected["tracks"][0]["input_channel"] = json!(1);
    expected["tracks"][1]["input_channel"] = json!(65535);
    assert_eq!(read_file(&file), expected);
    let project = Project::load(&file).unwrap();
    assert_eq!(&project, doc.project());
    let off = command("track input", &["t2", "off"]);
    let wire = serde_json::to_value(&off).unwrap();
    assert_eq!(wire["args"]["channel"], "off");
    doc.execute(serde_json::from_value(wire).unwrap()).unwrap();
    doc.project().save(&file).unwrap();
    assert!(read_file(&file)["tracks"][1].get("input_channel").is_none());
}

#[test]
fn invalid_channels_and_unknown_tracks_leave_the_document_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("portable.ffp");
    let mut doc = fixture();
    let before = doc.project().clone();
    let revision = doc.revision();
    for channel in ["0", "-1", "65536", "1.5"] {
        assert!(Command::parse_text("track input", &["t1", channel]).is_err());
    }
    assert!(doc.execute(command("track input", &["t9", "1"])).is_err());
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.revision(), revision);
    doc.project().save(&file).unwrap();
    let mut stored = read_file(&file);
    for malformed in [json!(0), json!(-1), json!(65536), json!(1.5), json!("1")] {
        stored["tracks"][0]["input_channel"] = malformed;
        fs::write(&file, serde_json::to_vec(&stored).unwrap()).unwrap();
        assert!(Project::load(&file).is_err(), "{stored}");
    }
}
