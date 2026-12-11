//! Read-only pitch probes for files and effective project sounds.
#![forbid(unsafe_code)]

use std::{fs, path::Path, process::Output};

use serde_json::Value;

#[path = "support/live.rs"]
mod live;
#[expect(
    dead_code,
    reason = "this test shares the WAV writer but not the chord fixture"
)]
#[path = "support/tones.rs"]
mod tones;

fn call(root: &Path, line: &str) -> Output {
    let args: Vec<_> = line.split_whitespace().chain(["--json"]).collect();
    live::run(root, &args)
}

fn reply(root: &Path, line: &str) -> Value {
    let output = call(root, line);
    assert!(
        output.status.success(),
        "{line}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("JSON reply")
}

fn error(root: &Path, line: &str, code: &str) {
    let output = call(root, line);
    assert_eq!(output.status.code(), Some(1), "{line}: {output:?}");
    let reply: Value = serde_json::from_slice(&output.stderr).expect("JSON error");
    assert_eq!(reply["error"]["code"], code, "{line}: {reply}");
    assert!(
        reply["error"]["hint"]
            .as_str()
            .is_some_and(|hint| !hint.is_empty())
    );
}

fn pitch(reply: &Value, note: &str, hz: f64, cents: f64) {
    assert_eq!(reply["note"], note, "{reply}");
    assert!(
        (reply["hz"].as_f64().expect("frequency") / hz - 1.0).abs() < 0.005,
        "{reply}"
    );
    assert!(
        (reply["cents"].as_f64().expect("detuning") - cents).abs() < 5.0,
        "{reply}"
    );
    assert!(
        (0.75..=1.0).contains(&reply["confidence"].as_f64().expect("confidence")),
        "{reply}"
    );
}

#[test]
fn measures_a_standalone_file_and_reports_no_pitch_for_silence() {
    let temp = live::dirs();
    let root = temp.path();
    let dir = root.join("client");
    tones::write_chords_wav(&dir.join("take.wav"), &[&[45]], 0.6, 44_100, 24.0);
    let measured = reply(root, "audio fundamental take.wav");
    assert_eq!(measured["file"], "take.wav");
    pitch(&measured, "A2", 110.0 * 2.0_f64.powf(0.02), 24.0);
    tones::write_chords_wav(&dir.join("silence.wav"), &[&[]], 0.6, 48_000, 0.0);
    let silence = reply(root, "audio fundamental silence.wav");
    for field in ["hz", "note", "cents"] {
        assert_eq!(silence.get(field), Some(&Value::Null));
    }
    assert_eq!(silence["confidence"].as_f64(), Some(0.0));
    error(root, "audio fundamental missing.wav", "audio_not_found");
}

fn seed(root: &Path) {
    let dir = root.join("client");
    live::project::save_empty(&dir.join("song.ffp"));
    tones::write_chords_wav(
        &dir.join("medley.wav"),
        &[&[36], &[33], &[40]],
        1.0,
        48_000,
        14.0,
    );
    tones::write_chords_wav(&dir.join("hit.wav"), &[&[33]], 0.65, 48_000, 14.0);
    for line in [
        "tempo set 120",
        "audio import medley.wav --length 1",
        "audio offset c1 1.25",
        "audio pitch c1 12",
        "clip loop c1 3",
        "patch new hit",
        "block add hit sampler",
        "sample set hit sampler1 hit.wav",
        "cable add hit sampler1.out out.in",
        "track add Sampler --patch hit",
        "kit new beats",
        "kit pad set beats C2 hit --pitch C5",
        "track add Drums --patch beats",
    ] {
        reply(root, &format!("-p song.ffp {line}"));
    }
}

#[test]
fn probes_the_shifted_clip_and_empty_kit_and_sampler_tracks() {
    let temp = live::dirs();
    let root = temp.path();
    seed(root);
    let song = root.join("client/song.ffp");
    let before = fs::read(&song).unwrap();
    let ratio = 2.0_f64.powf(14.0 / 1200.0);
    for (target, pad, probe, note, hz) in [
        ("c1", "", None, "A2", 110.0),
        ("t2", "", Some("C4"), "A1", 55.0),
        ("t3", " --pad C2", Some("C5"), "A2", 110.0),
    ] {
        let measured = reply(root, &format!("-p song.ffp tune detect {target}{pad}"));
        assert_eq!(measured["target"], target);
        assert_eq!(measured["probe_note"].as_str(), probe);
        assert_eq!(measured["pad"].as_str(), (!pad.is_empty()).then_some("C2"));
        pitch(&measured, note, hz * ratio, 14.0);
    }
    assert_eq!(fs::read(&song).unwrap(), before);

    for (suffix, code) in [
        ("t1", "audio_clip_required"),
        ("c1 --pad C2", "unexpected_pad"),
        ("t2 --pad C2", "unexpected_pad"),
        ("t3", "pad_required"),
        ("t3 --pad D2", "missing_pad"),
    ] {
        error(root, &format!("-p song.ffp tune detect {suffix}"), code);
    }
    reply(root, "-p song.ffp clip add t2 0 4");
    error(root, "-p song.ffp tune detect c2", "audio_clip_required");
    let mut doc = ff_core::Document::new(ff_core::Project::load(&song).unwrap());
    doc.execute(ff_core::Command::parse_text("track plugin", &["t2", "ff.fixture"]).unwrap())
        .unwrap();
    doc.project().save(&song).unwrap();
    error(root, "-p song.ffp tune detect t2", "hosted_instrument");
    fs::remove_file(root.join("client/medley.wav")).unwrap();
    fs::remove_file(root.join("client/hit.wav")).unwrap();
    error(root, "-p song.ffp tune detect c1", "missing_audio");
    error(root, "-p song.ffp tune detect t3 --pad C2", "missing_audio");
}

#[test]
fn probes_live_without_changing_state_transport_or_dirty_status() {
    let temp = live::dirs();
    let root = temp.path();
    seed(root);
    for file in ["song.ffp", "medley.wav", "hit.wav"] {
        fs::copy(
            root.join("client").join(file),
            root.join("server").join(file),
        )
        .unwrap();
    }
    let _session = live::Live::start(root);
    reply(root, "open ../server/song.ffp");
    let state = reply(root, "state");
    let status = reply(root, "status");
    assert_eq!(status["dirty"], false);
    // The server has a different working directory from the client.
    tones::write_chords_wav(
        &root.join("client/client-only.wav"),
        &[&[33]],
        0.5,
        48_000,
        0.0,
    );
    pitch(
        &reply(root, "audio fundamental client-only.wav"),
        "A1",
        55.0,
        0.0,
    );
    for line in ["tune detect c1", "tune detect t3 --pad C2"] {
        assert_eq!(
            reply(root, line),
            reply(root, &format!("-p song.ffp {line}"))
        );
    }
    assert_eq!(reply(root, "state"), state);
    let after = reply(root, "status");
    for field in ["transport", "dirty", "undo_depth", "redo_depth", "revision"] {
        assert_eq!(after[field], status[field], "{field}");
    }
}
