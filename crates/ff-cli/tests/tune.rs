//! Measured tuning edits on disk and in live history.
#![forbid(unsafe_code)]

use std::{fs, io::Write as _, path::Path, process::Stdio};

use serde_json::{Value, json};

#[path = "support/live.rs"]
mod live;
#[expect(dead_code, reason = "this fixture only needs single tones and silence")]
#[path = "support/tones.rs"]
mod tones;

fn call(root: &Path, line: &str) -> Value {
    let args: Vec<_> = line.split_whitespace().chain(["--json"]).collect();
    let out = live::run(root, &args);
    assert!(
        out.status.success(),
        "{line}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("JSON reply")
}

fn disk(root: &Path, line: &str) -> Value {
    call(root, &format!("-p song.ffp {line}"))
}

fn reject(root: &Path, line: &str, code: &str) {
    let song = root.join("client/song.ffp");
    let before = fs::read(&song).expect("saved project");
    let args: Vec<_> = ["-p", "song.ffp"]
        .into_iter()
        .chain(line.split_whitespace())
        .chain(["--json"])
        .collect();
    let out = live::run(root, &args);
    assert_eq!(out.status.code(), Some(1), "{line}: {out:?}");
    let err: Value = serde_json::from_slice(&out.stderr).expect("JSON error");
    assert_eq!(err["error"]["code"], code, "{line}: {err}");
    assert_eq!(fs::read(song).expect("saved project"), before);
}

fn seed(root: &Path, lines: &[&str]) {
    let dir = root.join("client");
    live::project::save_empty(&dir.join("song.ffp"));
    tones::write_chords_wav(&dir.join("hit.wav"), &[&[33]], 0.65, 48_000, 0.0);
    tones::write_chords_wav(&dir.join("silence.wav"), &[&[]], 0.65, 48_000, 0.0);
    for line in lines {
        disk(root, line);
    }
}

fn heard(measured: &Value, midi: u8, tolerance: f64) {
    let hz = 440.0 * 2.0_f64.powf((f64::from(midi) - 69.0) / 12.0);
    let actual = measured["hz"].as_f64().expect("stable fundamental");
    assert!(
        (1200.0 * (actual / hz).log2()).abs() <= tolerance,
        "{measured}"
    );
}

#[test]
fn shifts_the_current_clip_to_the_exact_octave_at_fixed_duration() {
    let temp = live::dirs();
    let root = temp.path();
    seed(root, &["audio import hit.wav", "audio fade c1 --in 0.1"]);
    reject(root, "tune set c1", "no_scale");
    let mut before = disk(root, "clip list");
    for (args, midi, expected) in [("G1", 31, -200), ("45", 45, 1200)] {
        let tuned = disk(root, &format!("tune set c1 --to {args}"));
        assert_eq!(tuned["target"], "c1");
        assert_eq!(tuned["pitch_cents"], expected);
        heard(&disk(root, "tune detect c1"), midi, 5.0);
        before["clips"][0]["pitch_cents"] = json!(expected);
        assert_eq!(before, disk(root, "clip list"));
    }
    reject(root, "tune set c1 --to B2", "pitch_out_of_range");
    disk(root, "audio import silence.wav");
    reject(root, "tune set c2 --to A1", "unknown_pitch");
}

#[test]
fn tunes_mapped_kick_and_synth_pads_without_changing_the_patches() {
    let temp = live::dirs();
    let root = temp.path();
    let mut kick = hound::WavWriter::create(
        root.join("client/kick.wav"),
        hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .unwrap();
    for frame in 0_u16..31_200 {
        let t = f32::from(frame) / 48_000.0;
        let (hz, gain) = if frame < 960 {
            (390.0, 0.8)
        } else {
            (55.0, 0.5 * (-8.0 * t).exp())
        };
        kick.write_sample(gain * (std::f32::consts::TAU * hz * t).sin())
            .unwrap();
    }
    kick.finalize().unwrap();
    seed(
        root,
        &[
            "patch new kick-hit",
            "block add kick-hit sampler",
            "sample set kick-hit sampler1 kick.wav",
            "cable add kick-hit sampler1.out out.in",
            "kit new beats",
            "kit pad set beats C2 kick-hit --label Kick",
            "kit pad set beats D2 factory:init --label Bass",
            "track add Drums --patch beats",
            "scale set D minor",
        ],
    );
    let mut kit = disk(root, "kit show beats");
    let kick_patch = disk(root, "patch show kick-hit");
    for (pad, args, midi, forwarded, idx) in [("C2", "root", 38, 65, 0), ("D2", "D4", 62, 62, 1)] {
        let result = disk(root, &format!("tune set t1 --pad {pad} --to {args}"));
        assert_eq!(result["pad"], pad);
        assert_eq!(result["pad_pitch"], forwarded);
        heard(
            &disk(root, &format!("tune detect t1 --pad {pad}")),
            midi,
            50.0,
        );
        kit["pads"][idx]["pitch"] = disk(root, "kit show beats")["pads"][idx]["pitch"].clone();
        assert_eq!(disk(root, "kit show beats"), kit);
    }
    assert_eq!(disk(root, "patch show kick-hit"), kick_patch);
    for line in [
        "patch new fixed",
        "block add fixed lfo",
        "block set fixed lfo1.rate 40",
        "cable add fixed lfo1.out out.in",
        "kit pad set beats E2 fixed",
    ] {
        disk(root, line);
    }
    reject(root, "tune set t1 --pad E2 --to F1", "cannot_tune");
    disk(root, "track add Other --patch beats");
    reject(root, "tune set t1 --pad D2 --to F4", "shared_sound");
    disk(root, "track patch t2 factory:drums");
    reject(root, "tune set t2 --pad C2 --to A1", "factory_kit");
    disk(root, "track patch t2 factory:init");
    reject(root, "tune set t2 --to A1", "unsupported_target");
}

#[test]
fn sampler_key_moves_opposite_the_probe_and_rejects_shared_or_mixed_graphs() {
    let temp = live::dirs();
    let root = temp.path();
    seed(
        root,
        &[
            "patch new hit",
            "block add hit sampler",
            "sample set hit sampler1 hit.wav",
            "cable add hit sampler1.out out.in",
            "track add Bass --patch hit",
        ],
    );
    let result = disk(root, "tune set t1 --to C2");
    assert_eq!(result["sampler_key"], 57);
    assert_eq!(result["delta_cents"], 300);
    heard(&disk(root, "tune detect t1"), 36, 50.0);
    disk(root, "kit new beats");
    disk(root, "kit pad set beats C2 hit");
    reject(root, "tune set t1 --to D2", "shared_sound");
    disk(root, "kit pad remove beats C2");
    disk(root, "block set hit sampler1.key 36");
    reject(root, "tune set t1 --to G9", "pitch_out_of_range");
    disk(root, "block add hit sampler");
    disk(root, "sample set hit sampler2 hit.wav");
    disk(root, "cable add hit sampler2.out out.in");
    reject(root, "tune set t1 --to D2", "unsupported_target");
}

#[test]
fn staged_tune_rolls_back_and_live_history_ignores_a_no_op() {
    let temp = live::dirs();
    let root = temp.path();
    seed(root, &[]);
    let _session = live::Live::start(root);
    call(root, "audio import hit.wav");
    call(root, "save tune.ffp");
    let clips = call(root, "clip list");
    let status = call(root, "status");
    assert_eq!(status["dirty"], false);
    assert_eq!(call(root, "tune set c1 --to A1")["already_tuned"], true);
    assert_eq!(call(root, "status"), status);
    let mut child = live::ff(root, "client", &["batch", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for line in [
        json!({"cmd":"scale set", "args":{"root":"G", "mode":"minor"}}),
        json!({"cmd":"tune set", "args":{"target":"c1"}}),
        json!({"cmd":"tune set", "args":{"target":"c99"}}),
    ] {
        writeln!(input, "{line}").unwrap();
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["error"]["code"], "unknown_clip", "{err}");
    assert_eq!(call(root, "clip list"), clips);
    assert_eq!(call(root, "status"), status);
    call(root, "tune set c1 --to G1");
    let tuned = call(root, "clip list");
    assert_eq!(
        call(root, "status")["undo_depth"],
        status["undo_depth"].as_u64().unwrap() + 1
    );
    call(root, "undo");
    assert_eq!(call(root, "clip list"), clips);
    call(root, "redo");
    assert_eq!(call(root, "clip list"), tuned);
}
