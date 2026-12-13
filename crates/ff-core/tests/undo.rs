//! Snapshot sharing, undo and atomic batches.

use std::{path::Path, sync::Arc};

use ff_core::{
    Command, Document, GestureId, Kind, Mode, Outcome, PreparedClapEdit, PreparedTune, Project,
    Root, Scale, Ticks, TuneSetting, init_patch, registry,
};

fn edit(name: &str, args: &[&str]) -> Command {
    Command::parse_text(name, args).expect("fixture command parses")
}

fn fixture() -> Document {
    let mut doc = Document::new(Project::new("fixture"));
    for command in [
        edit("track add", &["lead"]),
        edit("track add", &["bass"]),
        edit("note add", &["t1", "C4", "0", "1"]),
        edit("note add", &["t1", "E4", "0", "1"]),
        edit("note add", &["t1", "G4", "0.25", "1"]),
        edit("note add", &["t2", "C3", "1", "1"]),
    ] {
        doc.execute(command).expect("fixture edit succeeds");
    }
    doc
}

fn volume(db: f64) -> Command {
    Command::TrackVolume {
        track: "t1".into(),
        db,
    }
}

#[test]
fn a_gesture_publishes_every_edit_as_one_undo_step() {
    let mut doc = fixture();
    let before = doc.project().clone();
    let revision = doc.revision();
    let (undo, _) = doc.history_depths();
    for db in [-3.0, -6.0, -9.0] {
        doc.execute_gesture(volume(db), GestureId(1)).unwrap();
    }
    assert_eq!(doc.revision(), revision + 3);
    assert_eq!(doc.history_depths(), (undo + 1, 0));
    assert!((doc.project().tracks()[0].volume_db() + 9.0).abs() < f64::EPSILON);
    let after = doc.project().clone();
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
    doc.redo().unwrap();
    assert_eq!(doc.project(), &after);
}

#[test]
fn another_commit_or_history_move_ends_a_gesture() {
    let gesture = GestureId(1);
    for interrupt in ["gesture", "plain", "batch", "undo", "redo"] {
        let mut doc = fixture();
        doc.execute_gesture(volume(-3.0), gesture).unwrap();
        match interrupt {
            "gesture" => drop(doc.execute_gesture(volume(-6.0), GestureId(2)).unwrap()),
            "plain" => drop(doc.execute(volume(-6.0)).unwrap()),
            "batch" => drop(doc.execute_batch(vec![volume(-6.0)]).unwrap()),
            "undo" => drop(doc.undo().unwrap()),
            "redo" => {
                doc.undo().unwrap();
                doc.redo().unwrap();
            }
            _ => unreachable!(),
        }
        let before = doc.project().clone();
        let (undo, _) = doc.history_depths();
        doc.execute_gesture(volume(-9.0), gesture).unwrap();
        assert_eq!(doc.history_depths(), (undo + 1, 0), "after {interrupt}");
        doc.undo().unwrap();
        assert_eq!(doc.project(), &before, "after {interrupt}");
    }
}

#[test]
fn a_failed_edit_leaves_history_and_the_active_gesture_unchanged() {
    let mut doc = fixture();
    let before = doc.project().clone();
    let gesture = GestureId(1);
    doc.execute_gesture(volume(-3.0), gesture).unwrap();
    let after = doc.project().clone();
    let history = doc.history_depths();
    let revision = doc.revision();
    assert!(doc.execute_gesture(volume(f64::NAN), gesture).is_err());
    assert!(doc.execute_gesture(volume(f64::NAN), GestureId(2)).is_err());
    assert_eq!(doc.project(), &after);
    assert_eq!(doc.revision(), revision);
    assert_eq!(doc.history_depths(), history);
    doc.execute_gesture(volume(-6.0), gesture).unwrap();
    assert_eq!(doc.history_depths(), history);
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
}

#[test]
fn a_gesture_keeps_captured_clap_state_in_its_undo_entry() {
    let mut doc = fixture();
    doc.execute(edit("track plugin", &["t1", "ff.fixture"]))
        .unwrap();
    let mut before = doc.project().clone();
    let gesture = GestureId(1);
    doc.execute_gesture(volume(-3.0), gesture).unwrap();
    let source = Arc::clone(&doc.project().tracks()[0]);
    let state = Arc::from([42]);
    doc.capture_clap_state(&source, &state);
    before.capture_clap_state(&source, &state);
    doc.execute_gesture(volume(-6.0), gesture).unwrap();
    doc.undo().unwrap();
    assert_eq!(doc.project().tracks()[0].clap_state(), Some(&state));
    assert_eq!(doc.project(), &before);
}

fn prepared_clap_edit(name: &str) -> Command {
    // The engine prepares the plugin state before the document applies the edit.
    let track = "t1".into();
    let state = Some(PreparedClapEdit {
        bytes: Arc::from([1]),
        reply: serde_json::Value::Null,
    });
    match name {
        "plugin param set" => Command::PluginParamSet {
            target: track,
            param: "Level".into(),
            value: "0.25".into(),
            text: false,
            state,
        },
        "plugin preset load" => Command::PluginPresetLoad {
            target: track,
            preset: "plugin#quiet".into(),
            state,
        },
        _ => unreachable!("only CLAP state edits need this fixture"),
    }
}

fn prepared_audio_import() -> Command {
    // The engine prepares imports before they reach the document.
    Command::AudioImport {
        file: "audio/loop.wav".into(),
        track: None,
        start: None,
        length: Some(Ticks::BAR),
        seconds: Some(2.0),
        source_stem: Some("loop".into()),
    }
}

#[test]
fn undo_restores_a_pad_shared_by_two_tracks_without_changing_clips() {
    let mut doc = fixture();
    for (name, args) in [
        ("kit new", &["beats"][..]),
        (
            "kit pad set",
            &["beats", "C2", "init", "--pitch", "C3", "--label", "Kick"],
        ),
        ("track patch", &["t1", "beats"]),
        ("track patch", &["t2", "beats"]),
        ("kit new", &["copy", "--from", "beats"]),
    ] {
        doc.execute(edit(name, args)).unwrap();
    }
    let before = doc.project().clone();
    doc.execute(edit("kit pad set", &["beats", "C2", "pluck"]))
        .unwrap();
    let after = doc.project().clone();
    let pad = &after.kits()[0].pads()[0];
    assert_eq!(
        (&*pad.patch, &*pad.label, pad.pitch.midi()),
        ("pluck", "Kick", 48)
    );
    assert_eq!(after.kits()[1].pads(), before.kits()[0].pads());
    for (old, new) in before.tracks().iter().zip(after.tracks()) {
        assert!(Arc::ptr_eq(old, new));
        assert_eq!(new.patch(), Some("beats"));
    }
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
    doc.redo().unwrap();
    assert_eq!(doc.project(), &after);
}

fn prepare_kit_edit(doc: &mut Document, command: &str) {
    doc.execute(edit("kit new", &["beats"]))
        .expect("fresh fixture has no kit named beats");
    if command == "kit pad remove" {
        doc.execute(edit("kit pad set", &["beats", "C2", "init"]))
            .expect("the fixture kit has an empty pad map");
    }
}

fn fixture_for_edit(command: &str) -> Document {
    let mut doc = fixture();
    let kind = match command.strip_prefix("track insert ") {
        Some("move" | "remove" | "bypass" | "eq") => "eq",
        Some("compressor") => "compressor",
        _ => return doc,
    };
    doc.execute(edit("track insert add", &["t1", kind]))
        .expect("fixture track accepts inserts");
    if command == "track insert move" {
        doc.execute(edit("track insert add", &["t1", "compressor"]))
            .expect("fixture chain has a second position");
    }
    doc
}

fn write_import_fixtures(patch_file: &Path, kit_file: &Path) {
    init_patch()
        .export(patch_file)
        .expect("write a patch import fixture");
    let mut source = fixture();
    for command in [
        edit("patch new", &["hit", "--from", "init"]),
        edit("kit new", &["beats"]),
        edit("kit pad set", &["beats", "C2", "hit"]),
    ] {
        source.execute(command).expect("fixture edit succeeds");
    }
    source
        .project()
        .export_kit("beats", kit_file)
        .expect("write a kit import fixture");
}

fn prepare_audio_clip_edit(doc: &mut Document, name: &str) -> Option<String> {
    if !matches!(
        name,
        "audio offset"
            | "audio gain"
            | "audio source-tempo"
            | "audio swing"
            | "audio pitch"
            | "audio fade"
            | "audio crossfade"
            | "scale match"
    ) {
        return None;
    }
    let Outcome::AudioImport { clip, .. } = doc
        .execute(prepared_audio_import())
        .expect("import the audio fixture")
    else {
        unreachable!("audio import must return the new clip ID");
    };
    if name == "audio crossfade" {
        let Outcome::Clip { clip } = doc
            .execute(Command::ClipCopy {
                clip,
                start: Ticks::BAR,
                track: None,
                snapshot: None,
            })
            .expect("copy the fixture to the end of its first clip")
        else {
            unreachable!("clip copy must return the adjacent clip ID");
        };
        return Some(clip);
    }
    Some(clip)
}

fn prepared_scale_match(doc: &mut Document) -> Command {
    let clip =
        prepare_audio_clip_edit(doc, "scale match").expect("scale match has an audio fixture");
    doc.execute(edit("scale set", &["D", "minor"]))
        .expect("set the target scale for the fixture");
    // Supply the analysis result the engine would pass to the document.
    let detected = Scale {
        root: Root::E,
        mode: Mode::Minor,
    };
    Command::ScaleMatch {
        clip,
        resolved: Some((detected, -200)),
    }
}

fn prepared_tune(doc: &mut Document) -> Command {
    prepare_kit_edit(doc, "kit pad remove");
    doc.execute(edit("track patch", &["t1", "beats"]))
        .expect("assign the kit fixture");
    Command::TuneSet {
        target: "t1".into(),
        pad: Some("C2".parse().expect("valid receive note")),
        to: "root".into(),
        resolved: Some(PreparedTune {
            from_hz: 65.4,
            to_note: "D2".into(),
            delta_cents: 200,
            setting: TuneSetting::Pad {
                kit: "beats".into(),
                pad_pitch: "D2".parse().expect("valid forwarded pitch"),
            },
        }),
    }
}

#[test]
fn every_edit_round_trips_through_history() {
    let dir = tempfile::tempdir().unwrap();
    let patch_file = dir.path().join("pad.json");
    let kit_file = dir.path().join("beats.json");
    write_import_fixtures(&patch_file, &kit_file);
    // Batch uses stdin rather than command arguments and has a dedicated history test below.
    for spec in registry()
        .iter()
        .filter(|spec| spec.kind == Kind::Edit && spec.name != "batch")
    {
        let mut doc = fixture_for_edit(spec.name);
        let patch_example = matches!(spec.parts().0, "block" | "cable" | "sample")
            || matches!(spec.name, "patch rename" | "patch remove" | "track patch");
        if patch_example {
            doc.execute(edit("patch new", &["mypad", "--from", "init"]))
                .unwrap();
        }
        if matches!(spec.parts().0, "block" | "cable") && spec.name != "block add" {
            doc.execute(edit("block add", &["mypad", "osc", "--id", "osc2"]))
                .unwrap();
        }
        seed_edit(&mut doc, spec.name);
        let command = match spec.name {
            "audio import" => prepared_audio_import(),
            "scale match" => prepared_scale_match(&mut doc),
            "tune set" => prepared_tune(&mut doc),
            "plugin param set" | "plugin preset load" => {
                doc.execute(edit("track plugin", &["t1", "ff.fixture"]))
                    .unwrap();
                prepared_clap_edit(spec.name)
            }
            _ => {
                let audio_clip = prepare_audio_clip_edit(&mut doc, spec.name);
                let example = spec.example.strip_prefix("fast-forward ").unwrap();
                let mut words: Vec<_> = example
                    .strip_prefix(spec.name)
                    .unwrap()
                    .split_whitespace()
                    .collect();
                match spec.name {
                    "patch import" => words[0] = patch_file.to_str().unwrap(),
                    "kit import" => words[0] = kit_file.to_str().unwrap(),
                    // The engine supplies a project-relative path after copying the file.
                    "sample set" => words[2] = "audio/choir.wav",
                    _ => {
                        if let Some(clip) = &audio_clip {
                            words[0] = clip;
                        }
                    }
                }
                edit(spec.name, &words)
            }
        };
        assert_history_round_trip(doc, command);
    }
}

fn seed_edit(doc: &mut Document, name: &str) {
    if matches!(
        name.split(' ').next().unwrap_or_default(),
        "return" | "send"
    ) && name != "return add"
    {
        doc.execute(edit("return add", &["verb", "--effect", "reverb"]))
            .expect("the fixture accepts this setup edit");
    }
    if name.starts_with("master effect ") && name != "master effect add" {
        doc.execute(edit("master effect add", &["eq"]))
            .expect("the fixture accepts this setup edit");
    }
    match name {
        "automation remove" | "automation clear" | "automation move" | "automation enable" => {
            for beat in ["16", "32"] {
                doc.execute(edit("automation set", &["t1", "volume", beat, "-12"]))
                    .expect("the fixture accepts this setup edit");
            }
        }
        "send remove" => {
            doc.execute(edit("send set", &["t1", "r1", "-12"]))
                .expect("the fixture accepts this setup edit");
        }
        "return effect move" => {
            doc.execute(edit("return effect add", &["r1", "delay"]))
                .expect("the fixture accepts this setup edit");
        }
        "master effect move" => {
            doc.execute(edit("master effect add", &["compressor"]))
                .expect("the fixture accepts this setup edit");
        }
        "loop off" => {
            doc.execute(edit("loop on", &[]))
                .expect("the fixture accepts this setup edit");
        }
        "scale clear" | "scale fix" => {
            doc.execute(edit("scale set", &["D", "minor"]))
                .expect("the fixture accepts this setup edit");
            if name == "scale fix" {
                doc.execute(edit("note set", &["n1", "--pitch", "D#4"]))
                    .expect("the fixture accepts this setup edit");
            }
        }
        "note quantize" => {
            doc.execute(edit("note set", &["n1", "--start", "0.1"]))
                .expect("the fixture accepts this setup edit");
        }
        "track patch" => {
            doc.execute(edit("track patch", &["t1", "mypad"]))
                .expect("the fixture accepts this setup edit");
        }
        "cable remove" => {
            doc.execute(edit("cable add", &["mypad", "osc2.out", "filter1.in"]))
                .expect("the fixture accepts this setup edit");
        }
        "sample set" => {
            doc.execute(edit("block add", &["mypad", "sampler"]))
                .expect("the fixture accepts this setup edit");
        }
        "kit rename" | "kit remove" | "kit pad set" | "kit pad remove" => {
            prepare_kit_edit(doc, name);
        }
        _ => {}
    }
}

fn assert_history_round_trip(mut doc: Document, command: Command) {
    let name = command.spec().name;
    let before = doc.project().clone();
    doc.execute(command).expect("fixture edit succeeds");
    let after = doc.project().clone();
    assert_ne!(before, after, "{name} must actually edit the fixture");
    doc.undo().expect("edit can be undone");
    assert_eq!(doc.project(), &before, "undo {name}");
    doc.redo().expect("edit can be redone");
    assert_eq!(doc.project(), &after, "redo {name}");
}

#[test]
fn snapshots_share_unmodified_tracks_and_restore_ids() {
    let mut doc = fixture();
    let before = doc.project().clone();
    doc.execute(edit("note remove", &["n1"])).unwrap();
    assert!(!Arc::ptr_eq(
        &before.tracks()[0],
        &doc.project().tracks()[0]
    ));
    assert!(Arc::ptr_eq(&before.tracks()[1], &doc.project().tracks()[1]));
    doc.undo().unwrap();
    assert!(Arc::ptr_eq(&before.tracks()[0], &doc.project().tracks()[0]));

    doc.execute(edit("track add", &[])).unwrap();
    assert_eq!(doc.project().tracks()[2].id(), "t3");
    doc.undo().unwrap();
    assert_eq!(doc.project().tracks().len(), 2);
    doc.redo().unwrap();
    assert_eq!(doc.project().tracks()[2].id(), "t3");
    doc.undo().unwrap();
    doc.execute(edit("track add", &["replacement"])).unwrap();
    assert_eq!(doc.project().tracks()[2].id(), "t3");
    assert_eq!(doc.redo().unwrap_err().code(), "nothing_to_redo");
}

#[test]
fn batch_creates_one_undo_step_and_a_failure_changes_nothing() {
    let mut doc = Document::new(Project::new("batch"));
    assert_eq!(doc.undo().unwrap_err().code(), "nothing_to_undo");
    doc.execute(edit("track add", &[])).unwrap();
    let empty = doc.project().clone();
    let add = || edit("note add", &["t1", "C4", "0", "1"]);
    doc.execute_batch((0..64).map(|_| add()).collect()).unwrap();
    assert_eq!(doc.project().tracks()[0].notes().len(), 64);
    assert_eq!(doc.revision(), 2);
    let filled = doc.project().clone();
    doc.undo().unwrap();
    assert_eq!(doc.project(), &empty);
    let revision = doc.revision();
    let error = doc
        .execute_batch(vec![add(), add(), edit("track remove", &["t9"])])
        .unwrap_err();
    assert!(error.message().contains("line 3 (track remove)"));
    assert_eq!(doc.project(), &empty);
    assert_eq!(doc.revision(), revision);
    doc.execute_batch(vec![]).unwrap();
    assert_eq!(doc.revision(), revision);
    doc.redo().unwrap();
    assert_eq!(doc.project(), &filled);
}
