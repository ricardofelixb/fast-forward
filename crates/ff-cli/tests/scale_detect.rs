//! Source-only key detection and reports on saved projects.
#![forbid(unsafe_code)]

use std::{fs, path::Path, process::Output};

use serde_json::{Value, json};

#[path = "support/live.rs"]
mod live;
#[path = "support/tones.rs"]
mod tones;

const DM: &[&[u8]] = &[&[50, 57, 65], &[55, 58, 62], &[57, 60, 64], &[50, 57, 65]];

fn run(root: &Path, line: &str) -> Output {
    let args: Vec<_> = ["-p", "song.ffp"]
        .into_iter()
        .chain(line.split_whitespace())
        .collect();
    live::run(root, &args)
}

fn success(root: &Path, line: &str) -> Vec<u8> {
    let output = run(root, line);
    assert!(
        output.status.success(),
        "{line}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn reply(root: &Path, line: &str) -> Value {
    serde_json::from_slice(&success(root, &format!("{line} --json"))).expect("JSON reply")
}

fn seed_mixed_song(root: &Path) {
    let dir = root.join("client");
    live::project::save_empty(&dir.join("song.ffp"));
    let source = dir.join("medley.wav");
    tones::write_chords_wav(
        &source,
        &[DM, tones::E_MINOR, DM, DM].concat(),
        1.0,
        48_000,
        -12.0,
    );
    for command in [
        "tempo set 120",
        "scale set D minor",
        "track add Bass",
        "clip add t1 0 16",
        "note add t1 D3 0 4",
        "note add t1 A3 4 2",
        "note add t1 F3 6 3",
        "note add t1 G3 9 1",
        "note add t1 Bb3 10 1",
        "note add t1 C4 11 1",
        "note add t1 E3 12 1",
        "note add t1 D3 13 2.75",
        "note add t1 D#3 15.75 0.25",
        "clip loop c1 32",
        "audio import medley.wav --length 8",
        "audio offset c2 4",
        "clip loop c2 8",
        "kit new beats",
        "track add Drums --patch beats",
        "note add t3 C2 0 1",
        "track add Empty",
        "clip add t4 0 4",
    ] {
        success(root, command);
    }
}

#[test]
fn detects_a_melody_and_only_the_selected_pass_of_an_audio_file() {
    let temp = live::dirs();
    let root = temp.path();
    seed_mixed_song(root);
    let song = root.join("client/song.ffp");
    let before = fs::read(&song).unwrap();
    for (track, clip, name, kind, relation) in [
        ("t1", "c1", "D minor", "notes", "same"),
        ("t2", "c2", "E minor", "audio", "clash"),
    ] {
        let summary = reply(root, &format!("scale detect {track}"));
        let mut row = reply(root, &format!("scale detect {clip}"));
        assert_eq!(row["target"], clip);
        assert_eq!(row["track"], track);
        assert_eq!(row["name"], name);
        assert_eq!(row["kind"], kind);
        assert_eq!(row["match"], relation);
        let confidence = row["confidence"].as_f64().unwrap();
        assert!(confidence >= 0.2, "{row}");
        if kind == "audio" {
            let cents = row["tuning_cents"].as_i64().unwrap();
            assert!((cents + 12).abs() <= 3, "{row}");
            assert_eq!(success(root, "scale detect c2"),
                format!("c2 (t2): E minor, confidence {confidence:.2}, tuning {cents} cents: clash with D minor\n").as_bytes());
        } else {
            assert!(row.get("tuning_cents").is_none());
        }
        row["target"] = json!(track);
        assert_eq!(summary, row);
    }
    for target in ["t3", "c3"] {
        let output = run(root, &format!("scale detect {target} --json"));
        assert_eq!(output.status.code(), Some(1));
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["code"], "not_pitched");
    }
    let bytes = success(root, "scale report --json");
    assert_eq!(bytes, success(root, "scale report --json"));
    let report: Value = serde_json::from_slice(&bytes).unwrap();
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(
        rows.iter()
            .map(|row| row["target"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["t1", "c1", "t2", "c2", "t4", "c4"]
    );
    assert_eq!(
        report["skipped"],
        json!([
            {"target": "t3", "track": "t3", "reason": "kit"},
            {"target": "c3", "track": "t3", "reason": "kit"}
        ])
    );
    for row in &rows[..2] {
        assert_eq!(row["track"], "t1");
        assert_eq!(row["off_scale"], 1);
        assert_eq!(row["match"], "same");
    }
    for row in &rows[2..4] {
        assert_eq!(row["match"], "clash");
        assert!(row.get("off_scale").is_none());
    }
    for row in &rows[4..] {
        assert_eq!(row.get("root"), Some(&Value::Null));
        assert_eq!(row["match"], "unknown");
    }
    assert_eq!(
        reply(root, "scale detect t4").get("root"),
        Some(&Value::Null)
    );
    assert!(report["overall"]["root"].is_string(), "{report}");
    let text = String::from_utf8(success(root, "scale report")).unwrap();
    assert!(
        text.lines()
            .any(|line| line.starts_with("Overall: ") && line.contains("confidence"))
    );
    assert_eq!(fs::read(&song).unwrap(), before);
    success(root, "scale clear");
    assert!(
        reply(root, "scale report")["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row.get("match").is_none() && row.get("off_scale").is_none())
    );

    fs::remove_file(root.join("client/medley.wav")).unwrap();
    for command in ["scale detect c2 --json", "scale report --json"] {
        let output = run(root, command);
        assert_eq!(output.status.code(), Some(1));
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["code"], "missing_audio");
    }
}

#[test]
fn muted_clips_are_excluded_from_track_analysis_but_can_be_inspected() {
    let temp = live::dirs();
    let root = temp.path();
    seed_mixed_song(root);
    for (track, clip) in [("t1", "c1"), ("t2", "c2")] {
        let before = reply(root, &format!("scale detect {clip}"));
        success(root, &format!("clip mute {clip} on"));
        assert_eq!(reply(root, &format!("scale detect {clip}")), before);
        assert_eq!(
            reply(root, &format!("scale detect {track}"))["root"],
            Value::Null
        );
    }
    assert!(reply(root, "measure --track t2")["peak_dbfs"].is_null());
    fs::remove_file(root.join("client/medley.wav")).unwrap();
    assert!(reply(root, "measure")["peak_dbfs"].is_null());
    assert!(reply(root, "render silent.wav --to 8 --tail 0")["peak_dbfs"].is_null());
    let report = reply(root, "scale report");
    assert!(report["overall"]["root"].is_null());
    assert_eq!(
        report["skipped"][0],
        json!({"target": "c1", "track": "t1", "reason": "muted"})
    );
    assert_eq!(run(root, "scale detect c2").status.code(), Some(1));
}

#[test]
fn detection_and_report_use_the_clips_shifted_pitch() {
    let temp = live::dirs();
    let root = temp.path();
    seed_mixed_song(root);
    assert_eq!(reply(root, "scale detect c2")["name"], "E minor");
    success(root, "audio pitch c2 -2");
    let clip = reply(root, "scale detect c2");
    assert_eq!(clip["name"], "D minor");
    assert_eq!(clip["match"], "same");
    assert_eq!(reply(root, "scale detect t2")["name"], "D minor");
    let report = reply(root, "scale report");
    let row = report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["target"] == "c2")
        .unwrap();
    assert_eq!(row["name"], "D minor");
}

#[test]
fn overall_weights_each_source_once_at_its_played_duration() {
    let temp = live::dirs();
    let root = temp.path();
    let dir = root.join("client");
    live::project::save_empty(&dir.join("song.ffp"));
    for (file, chords) in [("em.wav", tones::E_MINOR), ("dm.wav", DM)] {
        tones::write_chords_wav(&dir.join(file), chords, 1.0, 48_000, 0.0);
    }
    for line in [
        "tempo set 120",
        "scale set D minor",
        "track add D",
        "clip add t1 0 4",
        "note add t1 D4 0 2 --vel 1",
        "clip loop c1 2",
        "track add Uncertain",
        "note add t2 A4 0 1",
        "note add t2 D#4 1 1",
        "audio import em.wav --start 16 --length 8",
        "audio import dm.wav --track t3 --length 12",
        "clip loop c3 16",
    ] {
        success(root, line);
    }
    let mut bins = [0.0; 12];
    bins[2] = 2.0;
    bins[9] = 0.5;
    bins[3] = 0.5;
    // The E minor clip plays 16 times. The D minor clip plays once and ends at EOF.
    for (file, seconds) in [("em.wav", 16.0 * 4.0), ("dm.wav", 4.0)] {
        let reading = reply(root, &format!("audio scale {file}"));
        for (weight, chroma) in bins.iter_mut().zip(reading["chroma"].as_array().unwrap()) {
            *weight += seconds * chroma.as_f64().unwrap();
        }
    }
    let expected = ff_dsp::estimate_key(&bins).unwrap();
    let report = reply(root, "scale report");
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows[5]["target"], "c4");
    assert_eq!(rows[6]["target"], "c3");
    let uncertain = &rows[2];
    assert_eq!(uncertain["match"], "unknown");
    assert_eq!(uncertain["root"], Value::Null);
    let confidence = uncertain["confidence"].as_f64().unwrap();
    assert!((0.0..0.2).contains(&confidence));
    let overall = &report["overall"];
    assert!(expected.confidence >= 0.2);
    assert_eq!(
        overall["root"],
        ff_core::Root::from_pitch_class(expected.root).as_str()
    );
    assert!((overall["confidence"].as_f64().unwrap() - expected.confidence).abs() < 1e-9);
    for (alternative, (_, _, score)) in overall["alternatives"]
        .as_array()
        .unwrap()
        .iter()
        .zip(expected.alternatives)
    {
        assert!((alternative["score"].as_f64().unwrap() - score).abs() < 1e-9);
    }
}

#[test]
fn live_queries_do_not_create_undo_steps() {
    let temp = live::dirs();
    let root = temp.path();
    let _server = live::Live::start(root);
    let call = |args: &[&str]| {
        let output = live::run(root, args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).expect("JSON reply")
    };
    call(&["track", "add", "Bass", "--json"]);
    let status = call(&["status", "--json"]);
    assert_eq!(call(&["scale", "detect", "t1", "--json"])["target"], "t1");
    assert_eq!(
        call(&["scale", "report", "--json"])["rows"][0]["target"],
        "t1"
    );
    assert_eq!(status["undo_depth"], 1);
    assert_eq!(call(&["status", "--json"]), status);
}
