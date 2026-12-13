//! The ordered insert chain is shared by MIDI and audio tracks on disk and live.
#![forbid(unsafe_code)]

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

#[path = "support/live.rs"]
mod support;

use serde_json::{Value, json};

fn ff(dir: &Path, mode: &[&str], args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
    command
        .current_dir(dir)
        .env("XDG_RUNTIME_DIR", dir)
        .args(mode)
        .args(args)
        .arg("--json");
    command
}

fn run(dir: &Path, mode: &[&str], args: &[&str]) -> Value {
    ok(args, &ff(dir, mode, args).output().expect("ff starts"))
}

fn ok(args: &[&str], output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("ff writes JSON")
}

#[test]
fn legacy_project_adds_and_reopens_ordered_inserts_on_both_track_kinds() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let file = dir.join("song.ffp");
    let disk = |args: &[&str]| run(dir, &["-p", "song.ffp"], args);
    run(dir, &[], &["project", "new", "song.ffp"]);
    let legacy = fs::read_to_string(&file).unwrap();
    assert!(!legacy.contains("\"inserts\""));
    assert!(!legacy.contains("\"insert\""));
    let list = |track| disk(&["track", "insert", "list", track]);
    assert_eq!(list("t1"), json!({"track": "t1", "inserts": []}));
    assert_eq!(list("t2")["inserts"], json!([]));

    let add = |track, kind| disk(&["track", "insert", "add", track, kind]);
    assert_eq!(add("t1", "eq"), json!({"track": "t1", "insert": "i1"}));
    assert_eq!(add("t1", "compressor")["insert"], "i2");
    assert_eq!(add("t2", "eq")["insert"], "i3");
    let first = list("t1");
    assert_eq!(first["inserts"][0]["kind"], "eq");
    assert_eq!(first["inserts"][1]["kind"], "compressor");
    disk(&["track", "insert", "move", "t1", "i2", "1"]);
    disk(&["track", "insert", "bypass", "t1", "i2", "on"]);
    let reopened = list("t1");
    assert_eq!(reopened["inserts"][0]["id"], "i2");
    assert_eq!(reopened["inserts"][0]["bypassed"], true);
    assert_eq!(reopened["inserts"][1], first["inserts"][0]);
    assert_eq!(list("t2")["inserts"][0]["id"], "i3");
    disk(&["track", "insert", "remove", "t1", "i1"]);
    assert_eq!(list("t1")["inserts"], json!([reopened["inserts"][0]]));
    assert_eq!(add("t1", "eq")["insert"], "i4");
}

fn error(output: &Output) -> Value {
    assert!(!output.status.success());
    serde_json::from_slice::<Value>(&output.stderr).expect("ff writes an error")["error"].clone()
}

fn run_batch(root: &Path, commands: &[Value]) -> Output {
    let mut child = support::ff(root, "client", &["batch", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("batch starts");
    let mut input = child.stdin.take().expect("batch input is piped");
    for command in commands {
        writeln!(input, "{command}").expect("batch reads its input");
    }
    drop(input);
    child.wait_with_output().expect("batch replies")
}

fn assert_clap_add_errors(disk: impl Fn(&[&str]) -> Output) {
    for (args, code) in [
        (
            &["clap", "--plugin", "ff.fixture"][..],
            "clap_effect_not_found",
        ),
        (&["clap"][..], "missing_plugin"),
        (&["eq", "--plugin", "ff.effect"][..], "unexpected_plugin"),
        (
            &["compressor", "--plugin", "ff.effect"][..],
            "unexpected_plugin",
        ),
    ] {
        let args = [&["track", "insert", "add", "t1"][..], args].concat();
        assert_eq!(error(&disk(&args))["code"], code, "{args:?}");
    }
}

fn render_and_measure(disk: impl Fn(&[&str]) -> Output) -> [Value; 2] {
    [
        &["render", "song.wav", "--bits", "32f"][..],
        &["measure", "--track", "t1"],
    ]
    .map(|args| ok(args, &disk(args)))
}

#[test]
fn installed_clap_effects_work_on_disk_and_in_live_history() {
    let root = support::dirs();
    let root = root.path();
    let system = root.join("system");
    fs::create_dir(&system).unwrap();
    fs::write(system.join("fixture.clap"), []).unwrap();
    let with_plugins = |mut command: Command| {
        command
            .env("FF_TEST_CLAP_SYSTEM_ROOT", &system)
            .env("CLAP_PATH", "");
        command
    };
    let dir = root.join("server");
    let mode = ["-p", "song.ffp"];
    let disk = |args: &[&str]| with_plugins(ff(&dir, &mode, args)).output().unwrap();
    let list = ["track", "insert", "list", "t1"];
    run(&dir, &[], &["project", "new", "song.ffp"]);

    assert_clap_add_errors(disk);
    let note = ["note", "add", "t1", "C4", "0", "1"];
    ok(&note, &disk(&note));
    let dry = render_and_measure(disk);
    let add = [
        "track",
        "insert",
        "add",
        "t1",
        "clap",
        "--plugin",
        "ff.effect",
    ];
    assert_eq!(
        ok(&add, &disk(&add)),
        json!({"track": "t1", "insert": "i1"})
    );
    for (dry, wet) in dry.iter().zip(render_and_measure(disk)) {
        assert!(wet["duration_s"].as_f64().unwrap() > dry["duration_s"].as_f64().unwrap());
        assert_ne!(wet["peak_dbfs"], dry["peak_dbfs"]);
    }
    let mut row = json!({"id": "i1", "kind": "clap", "bypassed": false, "plugin": "ff.effect", "state_bytes": 0});
    assert_eq!(ok(&list, &disk(&list))["inserts"], json!([row]));

    let path = dir.join("song.ffp");
    let mut song: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    song["tracks"][0]["inserts"][0]["state"] = json!("AP+A");
    fs::write(path, song.to_string()).unwrap();
    row["state_bytes"] = json!(3);
    assert_eq!(ok(&list, &disk(&list))["inserts"], json!([row]));
    assert_eq!(
        ok(&["state"], &disk(&["state"]))["tracks"][0]["inserts"],
        song["tracks"][0]["inserts"]
    );
    let text = support::ff(root, "server", &[&mode[..], &list].concat())
        .output()
        .unwrap();
    assert!(text.status.success());
    assert!(String::from_utf8_lossy(&text.stdout).contains("ff.effect"));

    let serve = support::ff(
        root,
        "server",
        &["serve", "song.ffp", "--no-audio", "--no-midi"],
    );
    let mut server = support::Live::spawn(with_plugins(serve), &root.join("run"));
    let client = |args: &[&str]| support::run(root, &[args, &["--json"]].concat());
    let live = |args: &[&str]| ok(args, &client(args));
    for args in [
        ["track", "insert", "eq", "t1", "i1", "2", "--gain-db", "3"].as_slice(),
        &["track", "insert", "compressor", "t1", "i1", "--ratio", "2"],
    ] {
        assert_eq!(error(&client(args))["code"], "wrong_insert_kind");
    }
    let eq = live(&["track", "insert", "add", "t1", "eq"]);
    assert_eq!(eq["insert"], "i2");
    let original = live(&list)["inserts"].clone();
    let batch = run_batch(
        root,
        &[
            json!({"cmd": "track insert add", "args": {"track": "t2", "kind": "clap", "plugin": "ff.effect"}}),
            json!({"cmd": "track insert bypass", "args": {"track": "t1", "insert": "i1", "on": true}}),
            json!({"cmd": "track insert move", "args": {"track": "t1", "insert": "i1", "position": 2}}),
        ],
    );
    assert_eq!(ok(&["batch"], &batch)["applied"], 3);
    let second_track = ["track", "insert", "list", "t2"];
    assert_eq!(live(&second_track)["inserts"][0]["id"], "i3");
    row["bypassed"] = json!(true);
    let edited = json!([original[1], row]);
    assert_eq!(live(&list)["inserts"], edited);
    live(&["undo"]);
    assert_eq!(live(&list)["inserts"], original);
    assert_eq!(live(&second_track)["inserts"], json!([]));
    live(&["redo"]);
    assert_eq!(live(&list)["inserts"], edited);
    live(&["track", "insert", "remove", "t1", "i1"]);
    assert_eq!(live(&list)["inserts"], json!([original[1]]));
    live(&["undo"]);
    assert_eq!(live(&list)["inserts"], edited);
    live(&["quit", "--force"]);
    assert!(server.0.wait().unwrap().success());
}

#[test]
fn live_batch_edits_settings_and_detector_removal_undo_restores_them() {
    let root = support::dirs();
    let root = root.path();
    let dir = root.join("server");
    let mut server = support::Live::start(root);
    let client = |args: &[&str]| support::run(root, &[args, &["--json"]].concat());
    let live = |args: &[&str]| ok(args, &client(args));
    let batch = |commands: &[Value]| run_batch(root, commands);
    let list = |track| live(&["track", "insert", "list", track]);
    let eq = json!({"cmd": "track insert eq", "args": {"track": "t1", "insert": "i1", "band": 2,
        "frequency-hz": 950, "gain-db": -5, "q": 2}});
    let compressor = |detector| {
        json!({"cmd": "track insert compressor", "args": {
        "track": "t2", "insert": "i2", "threshold-db": -22, "ratio": 3,
        "attack-ms": 8, "release-ms": 160, "makeup-db": 2, "detector": detector}})
    };
    live(&["track", "add", "MIDI"]);
    live(&["track", "add", "Audio", "--audio"]);
    live(&["track", "insert", "add", "t1", "eq"]);
    live(&["track", "insert", "add", "t2", "compressor"]);
    let defaults = (list("t1"), list("t2"));
    assert_eq!(defaults.0["inserts"][0]["bands"][0]["kind"], "low_shelf");
    assert_eq!(defaults.1["inserts"][0]["detector"], "internal");
    for invalid in ["t2", "t9"] {
        let failure = error(&batch(&[eq.clone(), compressor(invalid)]));
        assert_eq!(failure["code"], "invalid_detector");
        assert!(failure["message"].as_str().unwrap().contains("line 2"));
        assert_eq!((list("t1"), list("t2")), defaults);
    }
    assert_eq!(
        ok(&["batch"], &batch(&[eq, compressor("t1")]))["applied"],
        2
    );
    let edited = (list("t1"), list("t2"));
    assert_eq!(
        edited.0["inserts"][0]["bands"][1],
        json!({
            "kind": "peak", "frequency_hz": 950.0, "gain_db": -5.0, "q": 2.0
        })
    );
    assert_eq!(
        edited.1["inserts"][0],
        json!({"id": "i2", "kind": "compressor", "bypassed": false,
        "threshold_db": -22.0, "ratio": 3.0, "attack_ms": 8.0, "release_ms": 160.0,
        "makeup_db": 2.0, "detector": "t1"})
    );
    live(&["undo"]);
    assert_eq!((list("t1"), list("t2")), defaults);
    live(&["redo"]);
    assert_eq!((list("t1"), list("t2")), edited);

    live(&["track", "remove", "t1"]);
    let mut cleared = edited.1.clone();
    cleared["track"] = json!("t1");
    cleared["inserts"][0]["detector"] = json!("internal");
    assert_eq!(list("t1"), cleared);
    live(&["undo"]);
    assert_eq!((list("t1"), list("t2")), edited);
    live(&["redo"]);
    assert_eq!(list("t1"), cleared);
    live(&["undo"]);
    live(&["save"]);
    live(&["quit"]);
    assert!(server.0.wait().unwrap().success());
    let disk = |track| {
        run(
            &dir,
            &["-p", "Untitled.ffp"],
            &["track", "insert", "list", track],
        )
    };
    assert_eq!((disk("t1"), disk("t2")), edited);
}

#[test]
fn pass_bands_round_trip_and_only_accept_frequency_and_slope() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let mode = ["-p", "song.ffp"];
    let disk = |args: &[&str]| run(dir, &mode, args);
    let list = || disk(&["track", "insert", "list", "t1"])["inserts"][0]["bands"].clone();
    let edit = |args: &[&'static str]| [&["track", "insert", "eq", "t1", "i1"][..], args].concat();
    run(dir, &[], &["project", "new", "song.ffp"]);
    disk(&["track", "insert", "add", "t1", "eq"]);
    disk(&edit(&["1", "--gain-db", "6"]));
    disk(&edit(&[
        "1",
        "--shape",
        "high_pass",
        "--frequency-hz",
        "80",
        "--slope",
        "48",
    ]));
    let bands = list();
    assert_eq!(bands.as_array().unwrap().len(), 8);
    assert_eq!(
        bands[0],
        json!({"kind":"high_pass", "frequency_hz":80.0, "gain_db":0.0, "slope_db":48})
    );
    assert_eq!(disk(&["state"])["tracks"][0]["inserts"][0]["bands"], bands);
    for (args, message) in [
        (
            ["1", "--gain-db", "0"],
            "Gain is not available for a high-pass or low-pass band",
        ),
        (["1", "--q", "1"], "Q is only available for a peak band"),
        (
            ["2", "--slope", "24"],
            "Slope is only available for a high-pass or low-pass band",
        ),
        (
            ["1", "--slope", "36"],
            "EQ slope must be 12, 24 or 48 dB per octave",
        ),
        (["9", "--shape", "peak"], "from 1 to 8"),
    ] {
        let failure = error(&ff(dir, &mode, &edit(&args)).output().unwrap());
        assert!(
            failure["message"].as_str().unwrap().contains(message),
            "{failure}"
        );
    }
    assert_eq!(list(), bands);
    disk(&edit(&["1", "--shape", "peak"]));
    assert_eq!(
        list()[0],
        json!({"kind":"peak", "frequency_hz":80.0, "gain_db":0.0, "q":1.0})
    );
    disk(&edit(&["8", "--shape", "low_pass"]));
    assert_eq!(
        list()[7],
        json!({"kind":"low_pass", "frequency_hz":10000.0, "gain_db":0.0, "slope_db":24})
    );
    disk(&edit(&["8", "--slope", "12"]));
    disk(&edit(&["8", "--frequency-hz", "9000"]));
    assert_eq!(list()[7]["slope_db"], 12);
}

#[test]
fn invalid_saved_inserts_are_rejected_on_open() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let mode = ["-p", "song.ffp"];
    run(dir, &[], &["project", "new", "song.ffp"]);
    run(dir, &mode, &["track", "insert", "add", "t1", "eq"]);
    run(dir, &mode, &["track", "insert", "add", "t2", "compressor"]);
    let path = dir.join("song.ffp");
    let original: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for (field, invalid, message) in [
        (
            "/tracks/1/inserts/0/id",
            json!("i1"),
            "duplicate or invalid ID",
        ),
        ("/tracks/1/inserts/0/id", json!("i02"), "invalid insert ID"),
        (
            "/tracks/1/inserts/0/detector",
            json!("t2"),
            "different existing track",
        ),
        (
            "/tracks/1/inserts/0/detector",
            json!("t9"),
            "different existing track",
        ),
        (
            "/tracks/1/inserts/0/attack_ms",
            json!(0),
            "compressor attack",
        ),
        ("/tracks/0/inserts/0/bands/0/gain_db", json!(25), "EQ gain"),
    ] {
        let mut invalid_file = original.clone();
        *invalid_file.pointer_mut(field).unwrap() = invalid;
        fs::write(&path, serde_json::to_vec(&invalid_file).unwrap()).unwrap();
        let output = ff(dir, &mode, &["track", "insert", "list", "t2"])
            .output()
            .unwrap();
        let failure = error(&output);
        assert!(
            failure["message"].as_str().unwrap().contains(message),
            "{failure}"
        );
    }
}

#[test]
fn undone_insert_ids_are_not_reused_in_a_live_session() {
    let root = support::dirs();
    let root = root.path();
    let mut server = support::Live::start(root);
    let client = |args: &[&str]| support::run(root, &[args, &["--json"]].concat());
    let live = |args: &[&str]| ok(args, &client(args));
    let add = ["track", "insert", "add", "t1", "eq"];
    live(&["track", "add", "MIDI"]);
    assert_eq!(live(&add)["insert"], "i1");
    live(&["undo"]);
    assert_eq!(
        live(&["track", "insert", "list", "t1"])["inserts"],
        json!([])
    );
    assert_eq!(live(&add)["insert"], "i2");
    live(&["save"]);
    live(&["quit"]);
    assert!(server.0.wait().unwrap().success());
    assert_eq!(
        run(&root.join("server"), &["-p", "Untitled.ffp"], &add)["insert"],
        "i3"
    );
}
