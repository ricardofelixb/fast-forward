//! Check temporary listening audio and its report through the CLI.

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

#[path = "support/live/server.rs"]
mod server;

use hound::{SampleFormat, WavReader, WavSpec};
use serde_json::Value;
use tempfile::tempdir;

fn ff(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
    command
        .current_dir(dir)
        .env("XDG_RUNTIME_DIR", dir)
        .env("TMPDIR", dir)
        .args(args);
    command
}

fn run(dir: &Path, args: &[&str]) -> Vec<u8> {
    let output = ff(dir, args).output().expect("test binary can run");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn listen_measures_the_pcm_it_writes() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    run(
        dir,
        &["-p", "song.ffp", "note", "add", "t1", "C4", "0", "4"],
    );
    let text = String::from_utf8(run(
        dir,
        &[
            "-p", "song.ffp", "listen", "--from", "0", "--to", "4", "--json",
        ],
    ))
    .unwrap();
    let reply: Value = serde_json::from_str(&text).unwrap();
    let file = wav(&reply);
    assert!(Path::new(file).starts_with(dir));
    assert_no_payload(&text);
    insta::assert_snapshot!("disk_mix", text.replace(file, "[WAV]"));
    assert_eq!(
        WavReader::open(file).unwrap().spec(),
        WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        }
    );
    let decoded: Value =
        serde_json::from_slice(&run(dir, &["audio", "measure", file, "--json"])).unwrap();
    for key in ["peak_dbfs", "true_peak_dbtp", "rms_dbfs", "lufs"] {
        assert!(
            (reply["measured"][key].as_f64().unwrap() - decoded[key].as_f64().unwrap()).abs()
                <= 0.05 + 1e-12,
            "{key}"
        );
    }
    fs::remove_file(file).unwrap();
}

fn wav(report: &Value) -> &str {
    report["audio"]["file"]
        .as_str()
        .expect("report contains WAV path")
}

fn assert_no_payload(text: &str) {
    assert!(!text.contains("data:"));
    assert!(
        text.split(|c: char| !c.is_ascii_alphanumeric() && c != '+' && c != '/')
            .all(|s| s.len() < 120)
    );
}

fn json(dir: &Path, args: &[&str]) -> Value {
    serde_json::from_slice(&run(dir, &[args, &["--json"]].concat())).expect("CLI prints JSON")
}

fn edit(dir: &Path, args: &[&str]) {
    run(dir, &[&["-p", "song.ffp"][..], args].concat());
}

fn disk_listen(dir: &Path, args: &[&str]) -> Value {
    let reply = json(dir, &[&["-p", "song.ffp", "listen"][..], args].concat());
    fs::remove_file(wav(&reply)).expect("consume temporary WAV");
    reply
}

fn error(dir: &Path, args: &[&str]) -> Value {
    let reply = ff(
        dir,
        &[&["-p", "song.ffp", "listen", "--json"][..], args].concat(),
    )
    .output()
    .expect("CLI starts");
    assert_eq!(reply.status.code(), Some(1));
    let body: Value = serde_json::from_slice(&reply.stderr).expect("CLI prints JSON error");
    body["error"].clone()
}

#[test]
fn muted_track_text_still_describes_audible_pcm() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    edit(dir, &["track", "patch", "t1", "factory:pluck"]);
    edit(dir, &["note", "add", "t1", "C4", "0", "4"]);
    edit(dir, &["track", "mute", "t1", "on"]);
    let silent = disk_listen(dir, &["--from", "0", "--to", "4"]);
    assert_eq!(silent["measured"]["silent"], true);
    assert!(silent["measured"]["peak_dbfs"].is_null());
    let text = String::from_utf8(run(
        dir,
        &[
            "-p", "song.ffp", "listen", "--track", "t1", "--from", "0", "--to", "4", "--out",
            "solo.wav",
        ],
    ))
    .unwrap();
    assert_no_payload(&text);
    assert!(text.contains("Fresh render"));
    for word in ["heard", "sounds", "groove", "too loud"] {
        assert!(!text.contains(word));
    }
    assert!(text.contains("t1 is muted in the mix; this plays it alone."));
    assert!(text.contains("Measured from this WAV"));
    let path = dir.join("solo.wav");
    insta::assert_snapshot!("muted_track", text.replace(path.to_str().unwrap(), "[WAV]"));
    assert!(path.is_file());
}

#[test]
fn last_reports_its_own_errors_without_leaving_a_wav() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    for (args, code) in [
        (&["--last", "0"][..], "invalid_last"),
        (&["--last", "31"][..], "invalid_last"),
        (&["--last", "-1"][..], "invalid_last"),
        (
            &["--last", "5", "--track", "t1"][..],
            "listen_history_master_only",
        ),
        (&["--last", "30"][..], "listen_live_only"),
    ] {
        assert_eq!(error(dir, args)["code"], code);
    }
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
    let reply = ff(dir, &["-p", "song.ffp", "listen", "--last", "30"])
        .output()
        .unwrap();
    assert_eq!(reply.status.code(), Some(1));
    insta::assert_snapshot!(
        "history_disk_text",
        String::from_utf8(reply.stderr).unwrap()
    );
    let _server = server::Live::spawn(
        ff(dir, &["serve", "song.ffp", "--no-audio", "--no-midi"]),
        dir,
    );
    let reply = ff(dir, &["listen", "--last", "30", "--json"])
        .output()
        .unwrap();
    assert_eq!(reply.status.code(), Some(1));
    let stderr = String::from_utf8(reply.stderr).unwrap();
    let body: Value = serde_json::from_str(&stderr).unwrap();
    assert_eq!(body["error"]["code"], "listen_no_history");
    insta::assert_snapshot!("history_no_output_json", stderr);
}

#[test]
fn defaults_errors_and_tail_limits() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    for (args, code) in [
        (&[][..], "listen_empty_range"),
        (&["--to", "0"][..], "invalid_range"),
        (&["--from", "5", "--to", "4"][..], "invalid_range"),
        (&["--track", "t9"][..], "unknown_track"),
        (&["--from", "0", "--to", "96"][..], "listen_too_long"),
    ] {
        assert_eq!(error(dir, args)["code"], code);
    }
    assert_eq!(
        error(dir, &["--from", "0", "--to", "96"])["message"],
        "beats 0–96 last 48.0 s at 120 BPM; listen allows 30 s."
    );
    edit(dir, &["note", "add", "t1", "C4", "0", "40"]);
    edit(dir, &["loop", "set", "4", "12"]);
    edit(dir, &["loop", "on"]);
    let check = |args: &[&str], from, to, default, truncated| {
        let report = disk_listen(dir, args);
        let range = &report["range"];
        assert_eq!(range["from"]["beat"], from);
        assert_eq!(range["to"]["beat"], to);
        assert_eq!(range["default"], default);
        assert_eq!(range["truncated"], truncated);
        report
    };
    check(&[], 4.0, 12.0, "loop", false);
    edit(dir, &["loop", "off"]);
    check(&[], 0.0, 32.0, "start", false);
    check(&["--from", "30"], 30.0, 40.0, "partial", false);
    check(&["--to", "22"], 6.0, 22.0, "partial", false);
    edit(dir, &["tempo", "set", "60"]);
    let report = check(&["--tail", "2"], 0.0, 28.0, "start", true);
    assert_eq!(report["audio"]["duration_s"], 30.0);
    assert_eq!(report["tail_s"], 2.0);
    edit(dir, &["tempo", "set", "20"]);
    check(&["--to", "22"], 14.0, 22.0, "partial", true);
}

#[test]
fn live_matches_disk_and_uses_the_audition_side_without_trim() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    edit(dir, &["note", "add", "t1", "C4", "0", "4"]);
    let _server = server::Live::spawn(
        ff(dir, &["serve", "song.ffp", "--no-audio", "--no-midi"]),
        dir,
    );
    run(dir, &["track", "volume", "t1", "-4"]);
    run(dir, &["save"]);
    let disk = json(dir, &["-p", "song.ffp", "listen", "--out", "disk.wav"]);
    let live = json(dir, &["listen", "--out", "live.wav"]);
    for field in ["range", "tempo_bpm", "measured"] {
        assert_eq!(disk[field], live[field]);
    }
    assert_eq!(live["project"]["live"], true);
    assert_eq!(live["project"]["file"], "song.ffp");
    assert_eq!(live["project"]["dirty"], false);
    let baseline = fs::read(wav(&disk)).unwrap();
    assert_eq!(baseline, fs::read(wav(&live)).unwrap());
    run(dir, &["ab", "start", "Soft lead"]);
    run(dir, &["track", "volume", "t1", "-10"]);
    let before_match = json(dir, &["listen", "--out", "before-match.wav"]);
    run(dir, &["ab", "match", "on"]);
    let b = json(dir, &["listen", "--out", "b.wav"]);
    assert_eq!(
        b["project"]["ab"],
        serde_json::json!({"side":"b","title":"Soft lead"})
    );
    assert_eq!(b["project"]["dirty"], true);
    assert_ne!(baseline, fs::read(wav(&b)).unwrap());
    assert_eq!(
        fs::read(wav(&before_match)).unwrap(),
        fs::read(wav(&b)).unwrap()
    );
    run(dir, &["ab", "switch", "a"]);
    let a = json(dir, &["listen", "--out", "a.wav"]);
    assert_eq!(a["project"]["ab"]["side"], "a");
    assert_eq!(baseline, fs::read(wav(&a)).unwrap());
}

#[test]
fn captured_wav_uses_the_temporary_lease_without_consuming_history() {
    use ff_engine::{
        Session,
        input::{InputBackend, InputDevice, InputFailure, OpenedInput},
        ipc,
    };
    struct NoInput;
    impl InputBackend for NoInput {
        fn list(&mut self) -> Result<Vec<InputDevice>, InputFailure> {
            Ok(vec![])
        }
        fn open(&mut self, _: &str) -> Result<OpenedInput, InputFailure> {
            Err(InputFailure::NotFound)
        }
    }
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let session = Session::start_with_input(None, false, NoInput).unwrap();
    let server = ipc::Server::bind(&dir.join("fast-forward/ff.sock")).unwrap();
    let owner = session.clone();
    let thread = thread::spawn(move || server.run(&owner));
    run(dir, &["play"]);
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if session.status().transport.position >= 0.2 {
            break;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    run(dir, &["stop"]);
    let first = json(dir, &["listen", "--last", "30"]);
    assert_eq!(first["source"], "history");
    assert_eq!(first["audio"]["rate"], 48_000);
    let file = Path::new(wav(&first));
    assert_eq!(
        fs::metadata(file.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    let pcm = fs::read(file).unwrap();
    fs::remove_file(file).unwrap();
    let text =
        String::from_utf8(run(dir, &["listen", "--last", "30", "--out", "keep.wav"])).unwrap();
    assert!(text.starts_with(
        "Captured master output (actual playback, after A/B trim, before click and count-in):"
    ));
    assert!(text.contains("revision 0, play"));
    assert!(text.contains("Silent: peak below -90 dBFS."));
    assert_eq!(fs::read(dir.join("keep.wav")).unwrap(), pcm);
    run(dir, &["quit", "--force"]);
    thread.join().unwrap().unwrap();
}

#[test]
fn temporary_cleanup_does_not_touch_projects_exports_or_neighbors() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    let project = fs::read(dir.join("song.ffp")).unwrap();
    assert_eq!(
        error(dir, &["--to", "1", "--out", "song.ffp"])["message"],
        "the WAV path must not be the project file."
    );
    assert_eq!(fs::read(dir.join("song.ffp")).unwrap(), project);
    assert_eq!(error(dir, &[])["code"], "listen_empty_range");
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
    let reply = json(dir, &["-p", "song.ffp", "listen", "--to", "1"]);
    let file = Path::new(wav(&reply));
    let lease = file.parent().unwrap();
    assert_eq!(
        fs::metadata(lease).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert!(file.is_file());
    let explicit = lease.join("keep.wav");
    json(
        dir,
        &[
            "-p",
            "song.ffp",
            "listen",
            "--to",
            "1",
            "--out",
            explicit.to_str().unwrap(),
        ],
    );
    let data = fs::read(&explicit).unwrap();
    assert!(
        error(dir, &["--to", "1", "--out", explicit.to_str().unwrap()])["message"]
            .as_str()
            .unwrap()
            .contains("keep.wav")
    );
    fs::remove_file(file).unwrap();
    symlink(&explicit, file).unwrap();
    assert_eq!(fs::read(file).unwrap(), data);
    let second = json(dir, &["-p", "song.ffp", "listen", "--to", "1"]);
    let second = Path::new(wav(&second));
    fs::remove_file(second).unwrap();
    let clean = second.parent().unwrap();
    let end = Instant::now() + Duration::from_secs(4);
    while clean.exists() && Instant::now() < end {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(!clean.exists());
    assert!(fs::symlink_metadata(file).unwrap().is_symlink());
    assert_eq!(fs::read(explicit).unwrap(), data);
}
