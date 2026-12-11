//! Explicit key matching of audio clips on disk and in live sessions.
#![forbid(unsafe_code)]

use std::{
    fs,
    io::Write as _,
    path::Path,
    process::{Output, Stdio},
};

use serde_json::{Value, json};

#[path = "support/live.rs"]
mod live;
#[path = "support/tones.rs"]
mod tones;

const EM: &[&[u8]] = &[&[52, 59, 67], &[57, 60, 64], &[59, 62, 66], &[52, 59, 67]];

fn run(root: &Path, line: &str) -> Output {
    let args: Vec<_> = ["-p", "song.ffp"]
        .into_iter()
        .chain(line.split_whitespace())
        .chain(["--json"])
        .collect();
    live::run(root, &args)
}

fn reply(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("JSON reply")
}

fn error(output: &Output, code: &str) {
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stderr).expect("JSON error");
    assert_eq!(error["error"]["code"], code, "{error}");
}

fn batch(root: &Path, disk: bool, lines: &[Value]) -> Output {
    let mut args = if disk { vec!["-p", "song.ffp"] } else { vec![] };
    args.extend(["batch", "--json"]);
    let mut child = live::ff(root, "client", &args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("batch starts");
    let mut input = child.stdin.take().expect("piped stdin");
    for line in lines {
        writeln!(input, "{line}").expect("send batch line");
    }
    drop(input);
    child.wait_with_output().expect("batch completes")
}

fn seed(root: &Path, cents: f64) {
    let dir = root.join("client");
    live::project::save_empty(&dir.join("song.ffp"));
    tones::write_chords_wav(&dir.join("loop.wav"), EM, 1.0, 48_000, cents);
    reply(&run(root, "audio import loop.wav"));
}

#[test]
fn matches_detuned_e_minor_to_d_and_detection_hears_it() {
    let temp = live::dirs();
    let root = temp.path();
    seed(root, 15.0);
    reply(&run(root, "scale set D minor"));
    let matched = reply(&run(root, "scale match c1"));
    assert_eq!(matched["clip"], "c1");
    assert_eq!(
        matched["detected"],
        serde_json::json!({"root": "E", "mode": "minor"})
    );
    assert_eq!(matched["target_root"], "D");
    let delta = matched["delta_cents"].as_i64().unwrap();
    assert!((delta + 215).abs() <= 5, "{matched}");
    assert_eq!(matched["pitch_cents"], delta);
    let heard = reply(&run(root, "scale detect c1"));
    assert_eq!(heard["name"], "D minor");
    assert!(
        heard["tuning_cents"].as_i64().unwrap().abs() <= 5,
        "{heard}"
    );
}

#[test]
fn matches_the_current_shift_live_and_on_disk_and_keeps_one_undo_step() {
    let temp = live::dirs();
    let root = temp.path();
    seed(root, 15.0);
    reply(&run(root, "scale set D major"));
    reply(&run(root, "audio pitch c1 1"));
    let source = root.join("client/loop.wav");
    let original = fs::read(&source).unwrap();
    fs::copy(
        root.join("client/song.ffp"),
        root.join("server/session.ffp"),
    )
    .unwrap();
    fs::copy(&source, root.join("server/loop.wav")).unwrap();
    let _server = live::Live::start_with_project(root, Some("session.ffp"));
    let call = |args: &[&str]| reply(&live::run(root, args));
    let disk = reply(&run(root, "scale match c1"));
    assert_eq!(call(&["scale", "match", "c1", "--json"]), disk);
    assert_eq!(disk["detected"], json!({"root": "F", "mode": "minor"}));
    assert_eq!(disk["target_scale"], "D major");
    let pitch = disk["pitch_cents"].as_i64().unwrap();
    assert!((pitch + 215).abs() <= 5, "{disk}");
    assert_eq!(disk["delta_cents"], pitch - 100);
    let status = call(&["status", "--json"]);
    assert_eq!(status["undo_depth"], 1);
    let text = live::run(root, &["scale", "match", "c1"]);
    assert!(text.status.success(), "{text:?}");
    assert!(
        String::from_utf8(text.stdout)
            .unwrap()
            .contains("D minor → D major")
    );
    let matched = call(&["scale", "match", "c1", "--json"]);
    assert_eq!(matched["already_matched"], true);
    assert_eq!(matched["delta_cents"], 0);
    assert_eq!(call(&["status", "--json"]), status);
    let pitch_now = || call(&["clip", "list", "--json"])["clips"][0]["pitch_cents"].clone();
    call(&["undo", "--json"]);
    assert_eq!(pitch_now(), 100);
    call(&["redo", "--json"]);
    assert_eq!(pitch_now(), pitch);
    assert_eq!(fs::read(source).unwrap(), original);
    assert_eq!(fs::read(root.join("server/loop.wav")).unwrap(), original);
}

#[test]
fn tritone_goes_down_and_unusable_clips_leave_the_project_unchanged() {
    let temp = live::dirs();
    let root = temp.path();
    seed(root, 0.0);
    let project = root.join("client/song.ffp");
    let reject = |clip: &str, code| {
        let before = fs::read(&project).unwrap();
        error(&run(root, &format!("scale match {clip}")), code);
        assert_eq!(fs::read(&project).unwrap(), before);
    };
    reject("c1", "no_scale");
    reply(&run(root, "scale set Bb minor"));
    let matched = reply(&run(root, "scale match c1"));
    assert_eq!(matched["target_root"], "Bb");
    assert!((matched["delta_cents"].as_i64().unwrap() + 600).abs() <= 5);
    reply(&run(root, "audio pitch c1 12"));
    reply(&run(root, "scale set G minor"));
    reject("c1", "pitch_out_of_range");
    reply(&run(root, "track add notes"));
    reply(&run(root, "clip add t2 0 4"));
    reject("c2", "note_clip");
    tones::write_chords_wav(
        &root.join("client/weak.wav"),
        &[&[57], &[63]],
        1.0,
        48_000,
        0.0,
    );
    reply(&run(root, "audio import weak.wav"));
    let weak = reply(&run(root, "scale detect c3"));
    assert!(weak["confidence"].as_f64().unwrap() < 0.2, "{weak}");
    reject("c3", "unknown_key");
    fs::remove_file(root.join("client/loop.wav")).unwrap();
    reject("c1", "missing_audio");
}

#[test]
fn batch_uses_the_staged_scale_and_rolls_back_if_any_line_fails() {
    let temp = live::dirs();
    let root = temp.path();
    let _server = live::Live::start(root);
    seed(root, 15.0);
    reply(&live::run(root, &["audio", "import", "loop.wav", "--json"]));
    let staged = [
        json!({"cmd":"scale set", "args":{"root":"D", "mode":"minor"}}),
        json!({"cmd":"scale match", "args":{"clip":"c1"}}),
    ];
    let call = |args: &[&str]| reply(&live::run(root, args));
    let before = call(&["state", "--json"]);
    let status = call(&["status", "--json"]);
    let disk = root.join("client/song.ffp");
    let saved = fs::read(&disk).unwrap();
    for disk_batch in [true, false] {
        let mut lines = staged.to_vec();
        lines.push(json!({"cmd":"scale match", "args":{"clip":"c99"}}));
        error(&batch(root, disk_batch, &lines), "unknown_clip");
        lines[1]["args"]["resolved"] = json!([{"root":"E", "mode":"minor"}, 1200]);
        error(&batch(root, disk_batch, &lines[..2]), "invalid_argument");
    }
    assert_eq!(fs::read(disk).unwrap(), saved);
    assert_eq!(call(&["state", "--json"]), before);
    assert_eq!(call(&["status", "--json"]), status);
    for disk_batch in [true, false] {
        assert_eq!(reply(&batch(root, disk_batch, &staged))["applied"], 2);
    }
    let disk_clips = reply(&run(root, "clip list"));
    let live_clips = call(&["clip", "list", "--json"]);
    let pitch = disk_clips["clips"][0]["pitch_cents"].as_i64().unwrap();
    assert_eq!(live_clips["clips"][0]["pitch_cents"], pitch);
    assert!((pitch + 215).abs() <= 5);
    call(&["undo", "--json"]);
    let mut undone = call(&["state", "--json"]);
    assert_eq!(undone["revision"], before["revision"].as_u64().unwrap() + 2);
    undone["revision"] = before["revision"].clone();
    assert_eq!(undone, before);
}
