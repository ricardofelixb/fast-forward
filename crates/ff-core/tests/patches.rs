//! Patch edits, history and persistence through the public command interface.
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
fn loaded_project_patch_shadows_factory_without_hiding_qualified_graph() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    let mut doc = Document::new(Project::new("song"));
    edit(&mut doc, "track add Lead --patch init");
    doc.project().save(&file).unwrap();
    let mut data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    data["patches"] = json!([{ "name": "init", "blocks": [], "cables": [] }]);
    std::fs::write(&file, data.to_string()).unwrap();

    let project = Project::load(&file).unwrap();
    assert!(project.patch("init").unwrap().blocks().is_empty());
    assert!(!project.patch("factory:init").unwrap().blocks().is_empty());
    let mut doc = Document::new(project);
    edit(&mut doc, "track add Factory --patch factory:init");
    edit(&mut doc, "patch new project-copy --from init");
    edit(&mut doc, "patch new factory-copy --from factory:init");
    edit(&mut doc, "patch rename init local");
    let project = doc.project();
    assert_eq!(project.tracks()[0].patch(), "local");
    assert_eq!(project.tracks()[1].patch(), "factory:init");
    assert_eq!(project.patch("project-copy").unwrap().blocks().len(), 0);
    assert_eq!(
        project.patch("factory-copy").unwrap().blocks(),
        project.patch("factory:init").unwrap().blocks()
    );
    project.save(&file).unwrap();
    assert_eq!(*project, Project::load(&file).unwrap());
}

#[test]
fn an_unused_kit_protects_its_project_patch_but_not_the_factory_patch() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("song.ffp");
    let mut data = serde_json::to_value(Project::new("song")).unwrap();
    data["format"] = json!("fast-forward");
    data["format_version"] = json!(2);
    data["patches"] = json!([{ "name": "init", "blocks": [], "cables": [] }]);
    data["kits"] = json!([{ "name": "unused", "pads": [
        { "note": 36, "label": "Local", "patch": "init", "pitch": 60 },
        { "note": 38, "label": "Factory", "patch": "factory:init", "pitch": 60 }
    ] }]);
    std::fs::write(&file, data.to_string()).unwrap();
    let mut doc = Document::new(Project::load(&file).unwrap());
    let remove = |name: &str| Command::parse_text("patch remove", &[name]).expect("remove command");
    let before = doc.project().clone();
    let err = doc.execute(remove("init")).unwrap_err();
    assert!(err.message().contains("unused"), "{err}");
    assert_eq!(*doc.project(), before);
    edit(&mut doc, "patch rename init local");
    doc.project().save(&file).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved["kits"][0]["pads"][0]["patch"], "local");
    assert_eq!(saved["kits"][0]["pads"][1]["patch"], "factory:init");
    assert_eq!(*doc.project(), Project::load(&file).unwrap());
    assert!(doc.execute(remove("local")).is_err());

    let mut qualified_only = saved;
    qualified_only["kits"][0]["pads"][0]["patch"] = json!("factory:init");
    qualified_only["patches"][0]["name"] = json!("init");
    std::fs::write(&file, qualified_only.to_string()).unwrap();
    let mut doc = Document::new(Project::load(&file).unwrap());
    doc.execute(remove("init")).unwrap();
    assert!(doc.project().patches().is_empty());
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
        assert!(
            err.to_string().contains(&format!(
                "block ID {id:?} is reserved for the built-in endpoint {endpoint}"
            )),
            "{err}"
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
