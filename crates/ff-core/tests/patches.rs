//! Patch edits, history and persistence through the public command interface.
use std::error::Error;

use ff_core::{Command, Document, Project};
use serde_json::json;

fn edit(doc: &mut Document, line: &str) {
    let mut words = line.split_whitespace();
    let name = format!(
        "{} {}",
        words.next().expect("group"),
        words.next().expect("command")
    );
    let before = doc.project().clone();
    doc.execute(Command::parse_text(&name, &words.collect::<Vec<_>>()).expect("parse edit"))
        .expect("apply edit");
    let after = doc.project().clone();
    doc.undo().expect("undo");
    assert_eq!(*doc.project(), before);
    doc.redo().expect("redo");
    assert_eq!(*doc.project(), after);
}

#[test]
fn patch_edits_round_trip_with_history() {
    let mut doc = Document::new(Project::new("song"));
    for cmd in [
        "patch new empty",
        "patch remove empty",
        "patch new pad --from init",
        "block add pad osc",
        "block set pad osc2.detune 9",
        "cable add pad osc2.out filter1.in",
        "cable add pad note.vel osc2.pitch --amount -1",
        "cable remove pad note.vel osc2.pitch",
        "track add Lead --patch pad",
        "track add",
        "track patch t2 pad",
        "patch rename pad warm",
        "block remove warm osc2",
    ] {
        edit(&mut doc, cmd);
    }
    let project = doc.project();
    let patch = project.patch("warm").unwrap();
    assert_eq!(patch.blocks().len(), 4);
    assert_eq!(patch.cables().len(), 4);
    assert!(patch.reaches_output());
    assert_eq!(project.tracks()[0].patch(), "warm");
    assert_eq!(project.tracks()[1].patch(), "warm");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    project.save(&file).unwrap();
    assert_eq!(*project, Project::load(&file).unwrap());
    let mut data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(data["patches"].as_array().unwrap().len(), 1);
    data["tracks"][0]["patch"] = json!("gone");
    std::fs::write(&file, data.to_string()).unwrap();
    assert!(
        Project::load(&file)
            .unwrap_err()
            .to_string()
            .contains("t1 references missing patch \"gone\"")
    );
}

#[test]
fn track_outputs_cannot_feed_voice_blocks() {
    let mut doc = Document::new(Project::new("song"));
    for cmd in [
        "patch new pad --from init",
        "block add pad reverb",
        "cable add pad amp1.out reverb1.in",
        "cable add pad reverb1.out out.in",
    ] {
        edit(&mut doc, cmd);
    }
    for (target, expected) in [("filter1.in", "track scope"), ("reverb1.mix", "reverb1.in")] {
        let err = doc
            .execute(Command::parse_text("cable add", &["pad", "reverb1.out", target]).unwrap())
            .unwrap_err();
        assert!(err.message().contains(expected), "{err}");
        if target == "filter1.in" {
            assert!(err.message().contains("voice scope"), "{err}");
        }
    }
}

#[test]
fn project_load_rejects_reserved_block_ids() {
    let mut doc = Document::new(Project::new("song"));
    edit(&mut doc, "patch new pad");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    doc.project().save(&file).unwrap();
    let mut data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();

    for (id, endpoint) in [("out", "out.in"), ("note", "note.vel")] {
        data["patches"][0]["blocks"] = json!([{ "id": id, "kind": "amp" }]);
        std::fs::write(&file, data.to_string()).unwrap();
        let err = Project::load(&file).unwrap_err();
        let source = err.source().unwrap();
        assert!(
            source.to_string().contains(&format!(
                "block ID {id:?} is reserved for the built-in endpoint {endpoint}"
            )),
            "{source}"
        );
    }
}

#[test]
fn invalid_edits_leave_the_project_untouched_and_explain_choices() {
    let mut doc = Document::new(Project::new("song"));
    for cmd in [
        "patch new pad --from init",
        "track add Lead --patch pad",
        "block add pad lfo",
    ] {
        edit(&mut doc, cmd);
    }
    for (name, args, message) in [
        ("patch new", vec!["Bad"], "lowercase"),
        ("patch new", vec!["pad"], "already exists"),
        ("patch remove", vec!["pad"], "t1 (Lead)"),
        (
            "patch rename",
            vec!["init", "other"],
            "Copy it first: ff patch new mypad --from init",
        ),
        (
            "block add",
            vec!["pad", "other"],
            "osc, noise, filter, env, lfo, amp",
        ),
        (
            "block add",
            vec!["pad", "osc", "--id", "osc1"],
            "already exists",
        ),
        (
            "block remove",
            vec!["pad", "oops"],
            "osc1, filter1, env1, amp1, lfo1",
        ),
        (
            "block set",
            vec!["pad", "osc1.nope", "1"],
            "wave, octave, semi, detune, level",
        ),
        (
            "block set",
            vec!["pad", "filter1.cutoff", "99999"],
            "cutoff must be between 20 and 20000 Hz",
        ),
        (
            "block set",
            vec!["pad", "osc1.octave", "0.5"],
            "octave must be an integer",
        ),
        (
            "block set",
            vec!["pad", "osc1.wave", "pink"],
            "saw, sine, square, triangle",
        ),
        (
            "cable add",
            vec!["pad", "filter1.in", "amp1.in"],
            "filter1.out",
        ),
        ("cable add", vec!["pad", "note.gate", "out.in"], "note.vel"),
        ("cable add", vec!["pad", "amp1.out", "out.left"], "out.in"),
        (
            "cable add",
            vec!["pad", "amp1.out", "filter1.out"],
            "filter1.in, filter1.cutoff, filter1.resonance",
        ),
        (
            "cable add",
            vec!["pad", "lfo1.out", "amp1.cv", "--amount", "1"],
            "audio input",
        ),
        (
            "cable add",
            vec!["pad", "osc1.out", "filter1.in"],
            "already exists",
        ),
        (
            "cable add",
            vec!["pad", "amp1.out", "filter1.in"],
            "amp1 -> filter1 -> amp1",
        ),
        ("track add", vec!["--patch", "missing"], "keys, pad"),
    ] {
        let before = doc.project().clone();
        let revision = doc.revision();
        let err = Command::parse_text(name, &args)
            .and_then(|cmd| doc.execute(cmd))
            .unwrap_err();
        assert!(err.message().contains(message), "{name}: {err}");
        assert_eq!(*doc.project(), before);
        assert_eq!(doc.revision(), revision);
    }
    for _ in 5..32 {
        edit(&mut doc, "block add pad noise");
    }
    let err = doc
        .execute(Command::parse_text("block add", &["pad", "noise"]).unwrap())
        .unwrap_err();
    assert!(err.message().contains("32 blocks"));
}
