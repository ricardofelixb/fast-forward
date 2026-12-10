//! Patch edits, history and persistence through the public command interface.
use ff_core::{Command, Document, Project, factory_copy};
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
fn factory_copy_uses_the_first_free_name_and_assigns_the_copy() {
    let mut doc = Document::new(Project::new("song"));
    edit(&mut doc, "track add Lead --patch factory:init");
    let (name, _) = factory_copy(doc.project(), "t1").unwrap();
    assert_eq!(name, "init-1");
    edit(&mut doc, "patch new init-1");

    let (name, commands) = factory_copy(doc.project(), "t1").unwrap();
    assert_eq!(name, "init-2");
    assert_eq!(commands.len(), 2);
    doc.execute_batch(commands).unwrap();
    assert_eq!(doc.project().track("t1").unwrap().patch(), Some("init-2"));
    assert_eq!(
        doc.project().patch("init-2").unwrap().blocks(),
        doc.project().patch("factory:init").unwrap().blocks(),
    );
    assert!(factory_copy(doc.project(), "t1").is_none());
}

#[test]
fn patch_edits_round_trip_with_history() {
    let mut doc = Document::new(Project::new("song"));
    for cmd in [
        "patch new empty",
        "patch remove empty",
        "patch new mypad --from init",
        "block add mypad osc",
        "block set mypad osc2.detune 9",
        "cable add mypad osc2.out filter1.in",
        "cable add mypad note.vel osc2.pitch --amount -1",
        "cable remove mypad note.vel osc2.pitch",
        "track add Lead --patch mypad",
        "track add",
        "track patch t2 mypad",
        "patch rename mypad warm",
        "block remove warm osc2",
    ] {
        edit(&mut doc, cmd);
    }
    let project = doc.project();
    let patch = project.patch("warm").unwrap();
    assert_eq!(patch.blocks().len(), 4);
    assert_eq!(patch.cables().len(), 4);
    assert!(patch.reaches_output());
    assert_eq!(project.tracks()[0].patch(), Some("warm"));
    assert_eq!(project.tracks()[1].patch(), Some("warm"));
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
    assert_eq!(project.patch("init").unwrap().blocks(), []);
    assert_ne!(project.patch("factory:init").unwrap().blocks(), []);
    let mut doc = Document::new(project);
    edit(&mut doc, "track add Factory --patch factory:init");
    edit(&mut doc, "patch new project-copy --from init");
    edit(&mut doc, "patch new factory-copy --from factory:init");
    edit(&mut doc, "patch rename init local");
    let project = doc.project();
    assert_eq!(project.tracks()[0].patch(), Some("local"));
    assert_eq!(project.tracks()[1].patch(), Some("factory:init"));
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
    assert_eq!(doc.project().patches(), []);
}

#[test]
fn track_outputs_cannot_feed_voice_blocks() {
    let mut doc = Document::new(Project::new("song"));
    for cmd in [
        "patch new mypad --from init",
        "block add mypad reverb",
        "cable add mypad amp1.out reverb1.in",
        "cable add mypad reverb1.out out.in",
    ] {
        edit(&mut doc, cmd);
    }
    for (target, expected) in [("filter1.in", "track scope"), ("reverb1.mix", "reverb1.in")] {
        let err = doc
            .execute(Command::parse_text("cable add", &["mypad", "reverb1.out", target]).unwrap())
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
    edit(&mut doc, "patch new mypad");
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
        "patch new mypad --from init",
        "track add Lead --patch mypad",
        "block add mypad lfo",
    ] {
        edit(&mut doc, cmd);
    }
    for (name, args, message) in [
        ("patch new", vec!["Bad"], "lowercase"),
        ("patch new", vec!["mypad"], "already exists"),
        ("patch remove", vec!["mypad"], "t1 (Lead)"),
        (
            "patch rename",
            vec!["init", "other"],
            "Copy it first: fast-forward patch new mypad --from init",
        ),
        (
            "block add",
            vec!["mypad", "other"],
            "osc, noise, filter, env, lfo, amp",
        ),
        (
            "block add",
            vec!["mypad", "osc", "--id", "osc1"],
            "already exists",
        ),
        (
            "block remove",
            vec!["mypad", "oops"],
            "osc1, filter1, env1, amp1, lfo1",
        ),
        (
            "block set",
            vec!["mypad", "osc1.nope", "1"],
            "wave, octave, semi, detune, unison, spread, level",
        ),
        (
            "block set",
            vec!["mypad", "filter1.cutoff", "99999"],
            "cutoff must be between 20 and 20000 Hz",
        ),
        (
            "block set",
            vec!["mypad", "osc1.octave", "0.5"],
            "octave must be an integer",
        ),
        (
            "block set",
            vec!["mypad", "osc1.wave", "pink"],
            "saw, sine, square, triangle",
        ),
        (
            "cable add",
            vec!["mypad", "filter1.in", "amp1.in"],
            "filter1.out",
        ),
        (
            "cable add",
            vec!["mypad", "note.gate", "out.in"],
            "note.vel",
        ),
        ("cable add", vec!["mypad", "amp1.out", "out.left"], "out.in"),
        (
            "cable add",
            vec!["mypad", "amp1.out", "filter1.out"],
            "filter1.in, filter1.cutoff, filter1.resonance",
        ),
        (
            "cable add",
            vec!["mypad", "lfo1.out", "amp1.cv", "--amount", "1"],
            "audio input",
        ),
        (
            "cable add",
            vec!["mypad", "osc1.out", "filter1.in"],
            "already exists",
        ),
        (
            "cable add",
            vec!["mypad", "amp1.out", "filter1.in"],
            "amp1 -> filter1 -> amp1",
        ),
        ("track add", vec!["--patch", "missing"], ", mypad"),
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
}

#[test]
fn patch_rejects_a_block_beyond_its_limit() {
    let mut doc = Document::new(Project::new("song"));
    edit(&mut doc, "patch new mypad --from init");
    for _ in 4..32 {
        edit(&mut doc, "block add mypad noise");
    }
    let err = doc
        .execute(Command::parse_text("block add", &["mypad", "noise"]).unwrap())
        .unwrap_err();
    assert!(err.message().contains("32 blocks"));
}
