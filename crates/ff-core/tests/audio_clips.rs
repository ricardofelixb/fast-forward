//! Audio and note clips share the project file format.
#![forbid(unsafe_code)]

use std::{fs, path::Path};

use ff_core::{Command, CommandError, Document, Outcome, Project, Ticks};
use serde_json::{Value, json};
use tempfile::tempdir;

fn edit(doc: &mut Document, name: &str, args: &[&str]) -> Result<Outcome, CommandError> {
    doc.execute(Command::parse_text(name, args)?)
}

fn audio_value() -> Value {
    json!({"file":"audio/kick.wav","seconds":1.5,"offset":0.25,"gain_db":-3.0})
}

fn song() -> Value {
    json!({
        "format": "fast-forward", "format_version": 2, "name": "song", "tempo": 120,
        "loop": {"on":false,"start":0,"end":16},
        "master": {"volume_db":0.0,"limiter":true},
        "tracks": [
            {"id":"t1","name":"lead","kind":"notes","volume_db":0,"muted":false,"pan":0.0,"soloed":false,"sends":[],"automation":[],"patch":"init",
             "clips":[{"id":"c1","start":0,"length":4,"loops":1,"audio":null,"notes":[]}]},
            {"id":"t2","name":"drums","kind":"audio","volume_db":0,"muted":false,"pan":0.0,"soloed":false,"sends":[],"automation":[],"patch":"init",
             "clips":[{"id":"c2","start":0,"length":4,"loops":1,"audio":audio_value(),"notes":[]}]}
        ],
        "returns": [],
        "next_id": {"track":3,"note":2,"clip":3,"return":1}
    })
}

fn write(path: &Path, project: &Value) {
    fs::write(path, project.to_string()).expect("write test project");
}

fn document_with_audio() -> Document {
    let dir = tempdir().expect("test project directory");
    let path = dir.path().join("song.ffp");
    write(&path, &song());
    Document::new(Project::load(&path).expect("load test project"))
}

fn prepared_import(track: Option<&str>) -> Command {
    Command::AudioImport {
        file: "audio/kick.wav".into(),
        seconds: Some(0.5),
        source_stem: Some("kick".into()),
        track: track.map(str::to_owned),
        start: None,
        length: Some(Ticks::BAR),
    }
}

#[test]
fn audio_import_requires_preparation_and_undoes_track_and_clip_together() {
    let mut doc = Document::new(Project::new("song"));
    let error = edit(&mut doc, "audio import", &["kick.wav"]).unwrap_err();
    assert_eq!(error.code(), "invalid_command");
    assert!(
        Command::parse_wire(json!({
            "cmd": "audio import", "args": {"file": "kick.wav", "seconds": 0.5}
        }))
        .is_err()
    );
    assert_eq!(doc.history_depths(), (0, 0));

    let result = doc.execute(prepared_import(None)).unwrap();
    assert_eq!(
        json!(result),
        json!({"track":"t1","clip":"c1","file":"audio/kick.wav","seconds":0.5})
    );
    let track = doc.project().track("t1").unwrap();
    assert_eq!(track.name(), "kick");
    assert_eq!(json!(track)["kind"], "audio");
    let clip = &track.clips()[0];
    assert_eq!(clip.start(), Ticks::ZERO);
    assert_eq!(clip.length(), Ticks::BAR);
    assert_eq!(
        json!(clip.audio()),
        json!({"file":"audio/kick.wav","seconds":0.5,"offset":0.0,"gain_db":0.0,"source_tempo":120.0})
    );
    doc.undo().unwrap();
    assert_eq!(doc.project().tracks(), []);
    assert_eq!(doc.history_depths(), (0, 1));
}

#[test]
fn clip_offset_and_gain_are_separate_undo_steps() {
    let mut doc = Document::new(Project::new("song"));
    doc.execute(prepared_import(None)).unwrap();
    let initial = doc.project().clone();
    edit(&mut doc, "audio offset", &["c1", "0.25"]).unwrap();
    let trimmed = doc.project().clone();
    assert_eq!(
        json!(trimmed.tracks()[0].clips()[0].audio())["offset"],
        0.25
    );
    edit(&mut doc, "audio gain", &["c1", "-6"]).unwrap();
    let clip = json!(doc.project().tracks()[0].clips()[0]);
    assert_eq!(clip["audio"]["offset"], 0.25);
    assert_eq!(clip["audio"]["gain_db"], -6.0);
    doc.undo().unwrap();
    assert_eq!(doc.project(), &trimmed);
    doc.undo().unwrap();
    assert_eq!(doc.project(), &initial);
}

#[test]
fn clip_offset_and_gain_reject_invalid_edits_without_touching_history() {
    let mut doc = document_with_audio();
    let initial = doc.project().clone();
    for (command, clip, value, code, message) in [
        ("audio offset", "c2", "-0.1", "invalid_offset", None),
        (
            "audio offset",
            "c2",
            "1.5",
            "invalid_offset",
            Some("offset 1.5 is past the end of audio/kick.wav (1.50 s)."),
        ),
        (
            "audio gain",
            "c2",
            "13",
            "invalid_volume",
            Some("volume must be between -60 and 12 dB"),
        ),
        (
            "audio offset",
            "c1",
            "0.25",
            "note_clip",
            Some("c1 is a note clip; it has no audio."),
        ),
        (
            "audio gain",
            "c1",
            "-6",
            "note_clip",
            Some("c1 is a note clip; it has no audio."),
        ),
    ] {
        let error = edit(&mut doc, command, &[clip, value]).unwrap_err();
        assert_eq!(error.code(), code, "{command} {clip} {value}");
        if let Some(message) = message {
            assert_eq!(error.message(), message);
        }
    }
    assert_eq!(doc.project(), &initial);
    assert_eq!(doc.history_depths(), (0, 0));
    edit(&mut doc, "audio gain", &["c2", "12"]).unwrap();
    assert_eq!(
        json!(doc.project().tracks()[1].clips()[0].audio())["gain_db"],
        12.0
    );
}

#[test]
fn pitch_edits_validate_and_undo_without_changing_unshifted_files() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = document_with_audio();
    doc.project().save(&path).unwrap();
    let unshifted = fs::read(&path).unwrap();

    edit(&mut doc, "audio pitch", &["c2", "-2", "--cents", "15"]).unwrap();
    let audio = doc.project().clip("c2").unwrap().1.audio().unwrap();
    assert_eq!(json!(audio)["pitch_cents"], -185);
    doc.project().save(&path).unwrap();
    assert_eq!(&Project::load(&path).unwrap(), doc.project());
    doc.undo().unwrap();
    assert_eq!(doc.history_depths(), (0, 1));

    let error = edit(&mut doc, "audio pitch", &["c2", "12", "--cents", "15"]).unwrap_err();
    assert_eq!(
        error.message(),
        "audio pitch: pitch must stay within one octave (-1200 to 1200 cents)."
    );
    for args in [&["c2", "13"][..], &["c2", "0", "--cents", "100"]] {
        assert_eq!(
            edit(&mut doc, "audio pitch", args).unwrap_err().code(),
            "invalid_argument"
        );
    }
    assert_eq!(
        edit(&mut doc, "audio pitch", &["c1", "1"])
            .unwrap_err()
            .code(),
        "note_clip"
    );
    assert_eq!(doc.history_depths(), (0, 1));
    doc.project().save(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), unshifted);
    doc.redo().unwrap();
    edit(&mut doc, "audio pitch", &["c2", "0"]).unwrap();
    doc.project().save(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), unshifted);
}

#[test]
fn pitch_batch_is_one_undo_step() {
    let mut doc = document_with_audio();
    let before = doc.project().clone();
    let commands = [
        json!({"cmd":"audio pitch","args":{"clip":"c2","semitones":7}}),
        json!({"cmd":"audio pitch","args":{"clip":"c2","semitones":-2,"cents":15}}),
    ];
    doc.execute_batch(
        commands
            .map(|value| Command::parse_wire(value).unwrap())
            .into(),
    )
    .unwrap();
    assert_eq!(
        json!(doc.project().clip("c2").unwrap().1.audio())["pitch_cents"],
        -185
    );
    assert_eq!(doc.history_depths(), (1, 0));
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
}

#[test]
fn loading_rejects_out_of_range_clip_pitch() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut input = song();
    input["tracks"][1]["clips"][0]["audio"]["pitch_cents"] = json!(1300);
    write(&path, &input);
    assert_eq!(
        Project::load(&path).unwrap_err().to_string(),
        "invalid project: clip c2 has audio pitch outside -1200 to 1200 cents"
    );
}

#[test]
fn fade_edits_validate_lengths_and_undo_independently() {
    let mut doc = document_with_audio();
    let initial = doc.project().clone();
    let error = edit(&mut doc, "audio fade", &["c2", "--in", "3", "--out", "2"]).unwrap_err();
    assert_eq!(error.code(), "invalid_fade");
    assert!(error.message().contains("4 beats"));
    assert!(edit(&mut doc, "audio fade", &["c2", "--in", "-1"]).is_err());
    let error = edit(&mut doc, "audio crossfade", &["c2", "5"]).unwrap_err();
    assert_eq!(error.code(), "invalid_fade");
    assert!(error.message().contains("4 beats"));
    assert!(edit(&mut doc, "audio fade", &["c2"]).is_err());
    assert_eq!(
        edit(&mut doc, "audio fade", &["c1", "--in", "1"])
            .unwrap_err()
            .code(),
        "note_clip"
    );
    assert_eq!(doc.project(), &initial);
    assert_eq!(doc.history_depths(), (0, 0));

    edit(&mut doc, "clip loop", &["c2", "2"]).unwrap();
    let looped = doc.project().clone();
    edit(
        &mut doc,
        "audio fade",
        &["c2", "--in", "4", "--out", "3", "--curve", "linear"],
    )
    .unwrap();
    let faded = doc.project().clone();
    let mut expected = audio_value();
    expected["fade_in"] = json!(4.0);
    expected["fade_out"] = json!(3.0);
    expected["curve"] = json!("linear");
    assert_eq!(json!(doc.project().clip("c2").unwrap().1.audio()), expected);
    edit(&mut doc, "audio crossfade", &["c2", "4"]).unwrap();
    expected["crossfade"] = json!(4.0);
    assert_eq!(json!(doc.project().clip("c2").unwrap().1.audio()), expected);

    // Shortening the clip doesn't clear the saved values or make the file unloadable.
    edit(&mut doc, "clip length", &["c2", "1"]).unwrap();
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    doc.project().save(&path).unwrap();
    let loaded = Project::load(&path).unwrap();
    assert_eq!(json!(loaded.clip("c2").unwrap().1.audio()), expected);
    doc.undo().unwrap();
    doc.undo().unwrap();
    assert_eq!(doc.project(), &faded);
    doc.undo().unwrap();
    assert_eq!(doc.project(), &looped);
}

#[test]
fn audio_import_checks_track_kind_and_overlap_before_editing() {
    let mut doc = document_with_audio();
    let before = doc.project().clone();
    for (track, error) in [("t1", "note_track"), ("t2", "clip_overlap")] {
        assert_eq!(
            doc.execute(prepared_import(Some(track)))
                .unwrap_err()
                .code(),
            error
        );
    }
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.history_depths(), (0, 0));
}

#[test]
fn saves_required_fields_on_tracks_and_clips_in_order() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = Document::new(Project::new("song"));
    edit(&mut doc, "track add", &["lead"]).unwrap();
    edit(&mut doc, "clip add", &["t1", "0", "4"]).unwrap();
    edit(&mut doc, "note add", &["t1", "C4", "8", "1"]).unwrap();
    doc.project().save(&path).unwrap();
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("\"name\": \"lead\",\n      \"kind\": \"notes\","));
    assert_eq!(
        saved
            .matches("\"span_ticks\": 3840,\n          \"audio\": null,")
            .count(),
        2
    );
}

#[test]
fn audio_clips_round_trip_without_reading_the_referenced_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    write(&path, &song());
    let project = Project::load(&path).unwrap();
    project.save(&path).unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["tracks"][1]["kind"], "audio");
    assert_eq!(saved["tracks"][1]["clips"][0]["audio"], audio_value());
    assert_eq!(project, Project::load(&path).unwrap());
}

#[test]
fn loading_requires_kind_and_audio_keys() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    write(&path, &song());
    Project::load(&path).unwrap().save(&path).unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for (pointer, field) in [("/tracks/0", "kind"), ("/tracks/0/clips/0", "audio")] {
        let mut input = saved.clone();
        input
            .pointer_mut(pointer)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove(field);
        write(&path, &input);
        let error = Project::load(&path).unwrap_err().to_string();
        assert!(
            error.contains(&format!("missing field `{field}`")),
            "{error}"
        );
    }
}

#[test]
fn loading_rejects_audio_data_on_the_wrong_track_or_out_of_range() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    for (pointer, value, clip) in [
        ("/tracks/0/clips/0/audio", audio_value(), "c1"),
        ("/tracks/1/clips/0/audio", Value::Null, "c2"),
        (
            "/tracks/1/clips/0/notes",
            json!([{"id":"n1","pitch":60,"start":0,"length":1,"vel":100}]),
            "c2",
        ),
    ] {
        let mut input = song();
        *input.pointer_mut(pointer).unwrap() = value;
        write(&path, &input);
        let error = Project::load(&path).unwrap_err().to_string();
        assert!(
            error.starts_with(&format!("invalid project: clip {clip} ")),
            "{error}"
        );
    }
    for (field, value) in [
        ("file", json!("/kick.wav")),
        ("file", json!("audio/../kick.wav")),
        ("file", json!("")),
        ("file", json!("é".repeat(128))),
        ("seconds", json!(0)),
        ("seconds", json!(-1)),
        ("offset", json!(-0.01)),
        ("offset", json!(1.5)),
        ("gain_db", json!(-60.01)),
        ("gain_db", json!(12.01)),
    ] {
        let mut input = song();
        input["tracks"][1]["clips"][0]["audio"][field] = value;
        write(&path, &input);
        let error = Project::load(&path).unwrap_err().to_string();
        assert!(
            error.starts_with("invalid project: clip c2 "),
            "{field}: {error}"
        );
    }
}

#[test]
fn adding_an_audio_track_is_undoable_and_disallows_a_patch() {
    let mut doc = Document::new(Project::new("song"));
    let result = edit(&mut doc, "track add", &["drums", "--audio"]).unwrap();
    assert!(matches!(result, Outcome::Track { track } if track == "t1"));
    assert_eq!(doc.project().tracks()[0].name(), "drums");
    assert_eq!(json!(doc.project().tracks()[0])["kind"], "audio");
    doc.undo().unwrap();
    let error = edit(
        &mut doc,
        "track add",
        &["drums", "--audio", "--patch", "keys"],
    )
    .unwrap_err();
    assert_eq!(error.code(), "invalid_command");
    assert_eq!(error.message(), "an audio track has no patch.");
    assert_eq!(doc.project().tracks(), []);
    assert_eq!(doc.history_depths(), (0, 1));
}

#[test]
fn note_edits_refuse_an_audio_track_without_changing_project_or_history() {
    let mut doc = document_with_audio();
    let before = doc.project().clone();
    for (command, args) in [
        ("clip add", &["t2", "8", "4"][..]),
        ("note add", &["t2", "C4", "0", "1"]),
        ("note clear", &["t2"]),
        ("track patch", &["t2", "keys"]),
    ] {
        let err = edit(&mut doc, command, args).unwrap_err();
        assert_eq!(err.code(), "audio_track", "{command}");
        assert_eq!(err.message(), "t2 is an audio track; it holds audio clips.");
        assert_eq!(
            err.hint(),
            "Use a note track, or fast-forward track add NAME for a new one."
        );
    }
    let Err(err) = doc.project().notes_in("t2", None, None) else {
        panic!("note list accepted an audio track");
    };
    assert_eq!(err.code(), "audio_track");
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.history_depths(), (0, 0));
}

#[test]
fn moving_and_copying_clips_require_matching_track_kinds() {
    let mut doc = document_with_audio();
    let before = doc.project().clone();
    for command in ["clip move", "clip copy"] {
        let err = edit(&mut doc, command, &["c1", "8", "--track", "t2"]).unwrap_err();
        assert_eq!(err.code(), "audio_track", "{command}");
        let err = edit(&mut doc, command, &["c2", "8", "--track", "t1"]).unwrap_err();
        assert_eq!(err.code(), "note_track", "{command}");
        assert_eq!(err.message(), "t1 is a note track; it holds note clips.");
        assert_eq!(
            err.hint(),
            "Use an audio track, or leave out --track to make one."
        );
    }
    assert_eq!(doc.project(), &before);
    assert_eq!(doc.history_depths(), (0, 0));
}

#[test]
fn audio_clips_can_be_arranged_and_each_edit_undone() {
    let mut doc = document_with_audio();
    let before = doc.project().clone();
    let result = edit(&mut doc, "clip copy", &["c2", "8"]).unwrap();
    assert!(matches!(result, Outcome::Clip { clip } if clip == "c3"));
    let track = doc.project().track("t2").unwrap();
    assert_eq!(track.clips()[0].audio(), track.clips()[1].audio());
    assert_eq!(json!(track.clips()[1].audio()), audio_value());
    assert_eq!(
        track.clips()[1].start().beats().to_bits(),
        8.0_f64.to_bits()
    );
    doc.undo().unwrap();
    assert_eq!(doc.project(), &before);
    for (command, args, expected) in [
        (
            "clip move",
            &["c2", "4"][..],
            Some(json!({"start":4.0,"length":4.0,"span_ticks":3840})),
        ),
        (
            "clip loop",
            &["c2", "3"],
            Some(json!({"start":0.0,"length":4.0,"span_ticks":11520})),
        ),
        (
            "clip length",
            &["c2", "2"],
            Some(json!({"start":0.0,"length":2.0,"span_ticks":1920})),
        ),
        ("clip remove", &["c2"], None),
    ] {
        edit(&mut doc, command, args).unwrap();
        let clips = doc.project().track("t2").unwrap().clips();
        if let Some(expected) = expected {
            let clip = json!(clips[0]);
            for key in ["start", "length", "span_ticks"] {
                assert_eq!(clip[key], expected[key], "{command}");
            }
            assert_eq!(clip["audio"], audio_value());
        } else {
            assert_eq!(clips, []);
        }
        doc.undo().unwrap();
        assert_eq!(doc.project(), &before);
        assert_eq!(doc.history_depths(), (0, 1));
    }
}
