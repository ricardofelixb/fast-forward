//! Drive a real session from independent CLI processes.
#![forbid(unsafe_code)]

#[path = "support/live.rs"]
mod live;

use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Output, Stdio},
    thread,
};

use live::{Live, dirs, ff, project, run};
use serde_json::Value;

fn ok(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn json_ok(output: Output) -> Value {
    serde_json::from_slice(&ok(output)).expect("ff writes JSON")
}

fn fails(output: Output, message: &str) {
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).expect("ff writes UTF-8 errors");
    assert!(
        stderr.contains(message),
        "expected {message:?}, got {stderr:?}"
    );
}

#[test]
fn untitled_and_explicit_new_projects_share_clean_starter_tracks() {
    let root = dirs();
    let root = root.path();
    let mut live = Live::start_with_project(root, None);
    let state = || json_ok(run(root, &["state", "--json"]));
    let status = || json_ok(run(root, &["status", "--json"]));
    let initial = state();
    let tracks = initial["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 2);
    for (track, id, kind) in [(&tracks[0], "t1", "notes"), (&tracks[1], "t2", "audio")] {
        assert_eq!(track["id"], id);
        assert_eq!(track["kind"], kind);
        assert_eq!(track["clips"], serde_json::json!([]));
    }
    assert_eq!(tracks[0]["patch"], "init");
    let before = status();
    assert_eq!(
        before["controller"],
        serde_json::json!({"state": "disabled", "model": null, "verified": null, "hint": null})
    );
    let text = String::from_utf8(ok(run(root, &["status"]))).unwrap();
    assert!(text.lines().any(|line| line == "Controller: disabled."));
    assert_eq!(before["project_path"], Value::Null);
    assert_eq!(before["armed"], "t1");
    assert_eq!(before["recording"], false);
    assert_eq!(before["input"]["selected"], Value::Null);
    assert_eq!(before["hum"]["mode"], "off");
    assert_eq!(before["dirty"], false);
    assert_eq!(before["undo_depth"], 0);
    assert_eq!(before["redo_depth"], 0);
    assert_eq!(fs::read_dir(root.join("server")).unwrap().count(), 0);
    fails(run(root, &["undo"]), "nothing to undo");

    ok(run(root, &["project", "new", "new.ffp"]));
    let saved = json_ok(run(root, &["-p", "new.ffp", "state", "--json"]));
    assert_eq!(saved["tracks"], initial["tracks"]);
    ok(run(root, &["quit"]));
    assert!(live.0.wait().unwrap().success());

    let _live = Live::start_with_project(root, Some("../client/new.ffp"));
    assert_eq!(state()["tracks"], initial["tracks"]);
    assert_eq!(status()["armed"], "t1");

    let empty = root.join("client/empty.ffp");
    project::save_empty(&empty);
    let empty_bytes = fs::read(&empty).unwrap();
    ok(run(root, &["open", "empty.ffp"]));
    assert_eq!(state()["tracks"], serde_json::json!([]));
    assert_eq!(status()["armed"], Value::Null);
    assert_eq!(fs::read(&empty).unwrap(), empty_bytes);
    ok(run(root, &["open", "new.ffp"]));
    assert_eq!(
        json_ok(run(root, &["track", "add", "extra", "--json"]))["track"],
        "t3"
    );
    ok(run(root, &["undo"]));
    assert_eq!(state()["tracks"], initial["tracks"]);
}

#[test]
fn automation_edits_and_queries_use_live_history() {
    let root = dirs();
    let root = root.path();
    let _live = Live::start(root);
    ok(run(root, &["track", "add", "lead"]));
    for (beat, value) in [("0", "0"), ("32", "-60")] {
        ok(run(
            root,
            &["automation", "set", "t1", "volume", beat, value],
        ));
    }
    let at = || {
        json_ok(run(
            root,
            &["automation", "list", "t1", "--at", "16", "--json"],
        ))
    };
    let with_fade = at();
    assert_eq!(with_fade["tracks"][0]["lanes"][0]["value"], -30.0);
    ok(run(root, &["undo"]));
    assert_eq!(at()["tracks"][0]["lanes"][0]["value"], 0.0);
    ok(run(root, &["redo"]));
    assert_eq!(at(), with_fade);
}

#[test]
fn solo_confirmation_reports_the_committed_toggle_over_ipc() {
    let root = dirs();
    let root = root.path();
    let _live = Live::start(root);
    ok(run(root, &["track", "add", "lead"]));
    ok(run(root, &["track", "mute", "t1"]));
    assert_eq!(ok(run(root, &["track", "solo", "t1"])), b"Soloed t1.\n");
    let rows = json_ok(run(root, &["track", "list", "--json"]));
    assert_eq!(rows["tracks"][0]["audible"], true);
    assert_eq!(ok(run(root, &["track", "solo", "t1"])), b"Unsoloed t1.\n");
    assert_eq!(
        json_ok(run(root, &["track", "solo", "t1", "on", "--json"])),
        serde_json::json!({"command": "track solo"})
    );
}

#[test]
fn master_confirmation_and_undo_use_the_committed_state() {
    let root = dirs();
    let root = root.path();
    let _live = Live::start(root);
    assert_eq!(
        ok(run(root, &["master", "volume", "-3"])),
        b"Master at -3.0 dB.\n"
    );
    assert_eq!(ok(run(root, &["master", "limiter"])), b"Limiter off.\n");
    let master = || json_ok(run(root, &["state", "--json"]))["master"].clone();
    let bypassed = serde_json::json!({"volume_db": -3.0, "limiter": false, "limiter_gain_db": 0.0});
    assert_eq!(master(), bypassed);
    assert_eq!(
        ok(run(root, &["master", "limiter", "--gain-db", "6"])),
        b"Limiter off. Input gain: 6.0 dB.\n"
    );
    let edits = r#"{"cmd":"master limiter","args":{"on":true,"gain-db":9}}"#;
    assert_eq!(json_ok(apply_batch(root, edits).unwrap())["applied"], 1);
    let mut driven =
        serde_json::json!({"volume_db": -3.0, "limiter": true, "limiter_gain_db": 9.0});
    assert_eq!(master(), driven);
    driven["effects"] = serde_json::json!([]);
    assert_eq!(json_ok(run(root, &["mixer", "--json"]))["master"], driven);
    ok(run(root, &["undo"]));
    assert_eq!(master()["limiter"], false);
    assert_eq!(master()["limiter_gain_db"], 6.0);
    ok(run(root, &["undo"]));
    assert_eq!(master(), bypassed);
    ok(run(root, &["undo"]));
    ok(run(root, &["undo"]));
    assert_eq!(
        master(),
        serde_json::json!({"volume_db": 0.0, "limiter": true, "limiter_gain_db": 0.0})
    );
}

#[test]
fn live_mixer_shows_returns_and_undoes_sends() {
    let root = dirs();
    let root = root.path();
    let _live = Live::start(root);
    ok(run(root, &["track", "add", "lead"]));
    assert_eq!(
        json_ok(run(
            root,
            &["return", "add", "verb", "--effect", "reverb", "--json"]
        )),
        serde_json::json!({"return": "r1"})
    );
    ok(run(
        root,
        &["return", "effect", "set", "r1", "reverb1.size", "0.8"],
    ));
    assert_eq!(
        ok(run(root, &["send", "set", "t1", "r1", "-12"])),
        b"Sent t1 to r1 at -12.0 dB.\n"
    );
    let mixer = || json_ok(run(root, &["mixer", "--json"]));
    let before = mixer();
    assert_eq!(
        before["master"],
        serde_json::json!({"volume_db": 0.0, "limiter": true, "limiter_gain_db": 0.0, "effects": []})
    );
    assert_eq!(
        before["tracks"][0]["sends"],
        serde_json::json!([{"return": "r1", "level_db": -12.0}])
    );
    ok(run(root, &["undo"]));
    let after = mixer();
    assert_eq!(after["returns"][0]["id"], "r1");
    assert_eq!(after["returns"][0]["effects"][0]["params"]["size"], 0.8);
    assert_eq!(after["tracks"][0]["sends"], serde_json::json!([]));
}

fn apply_batch(root: &Path, lines: &str) -> std::io::Result<Output> {
    let mut batch = ff(root, "client", &["batch", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    batch
        .stdin
        .take()
        .expect("child stdin was piped")
        .write_all(lines.as_bytes())?;
    batch.wait_with_output()
}

fn apply_note_batch(root: &Path) -> std::io::Result<Output> {
    let lines = (1..=10)
        .map(|beat| {
            serde_json::json!({"cmd":"note add","args":{
                "track":"t1","pitch":"E4","start":beat,"length":1
            }})
            .to_string()
        })
        .collect::<Vec<_>>();
    apply_batch(root, &lines.join("\n"))
}

#[test]
fn live_kit_batch_is_one_undo_and_a_bad_last_edit_is_atomic() {
    let root = dirs();
    let root = root.path();
    let _live = Live::start(root);
    let state = || {
        let mut state = json_ok(run(root, &["state", "--json"]));
        state
            .as_object_mut()
            .expect("project object")
            .remove("revision");
        state
    };
    let revision = || json_ok(run(root, &["status", "--json"]))["revision"].clone();
    let before = state();
    let edits = r#"
{"cmd":"kit new","args":{"name":"beats"}}
{"cmd":"kit pad set","args":{"kit":"beats","note":36,"patch":"init"}}
{"cmd":"track add","args":{"name":"drums","patch":"beats"}}
{"cmd":"track add","args":{"name":"accents","patch":"beats"}}
"#;
    assert_eq!(json_ok(apply_batch(root, edits).unwrap())["applied"], 4);
    assert_eq!(revision(), 1);
    let show = json_ok(run(root, &["kit", "show", "beats", "--json"]));
    assert_eq!(show["tracks"], serde_json::json!(["t1", "t2"]));
    assert_eq!(show["pads"][0]["note"], 36);
    let after = state();
    ok(run(root, &["undo"]));
    assert_eq!(state(), before);
    ok(run(root, &["redo"]));
    assert_eq!(state(), after);
    let before_failure = revision();
    let bad = r#"
{"cmd":"kit new","args":{"name":"copy","from":"beats"}}
{"cmd":"track patch","args":{"track":"t2","patch":"copy"}}
{"cmd":"kit pad remove","args":{"kit":"copy","note":38}}
"#;
    fails(apply_batch(root, bad).unwrap(), "no pad at MIDI note 38");
    assert_eq!(state(), after);
    assert_eq!(revision(), before_failure);
}

#[test]
fn live_import_resolves_client_paths_and_undo_keeps_the_media() {
    let tmp = dirs();
    let root = tmp.path();
    let client_path = root.join("client/loop.wav");
    fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../ff-engine/tests/fixtures/tone-mono.wav"
        ),
        &client_path,
    )
    .unwrap();
    project::save_empty(&root.join("server/song.ffp"));
    let _live = Live::start_with_project(root, Some("song.ffp"));
    let imported = json_ok(run(root, &["audio", "import", "loop.wav", "--json"]));
    assert_eq!(
        imported,
        serde_json::json!({"file":"audio/loop.wav", "track":"t1", "clip":"c1", "seconds":0.5})
    );
    fs::remove_file(client_path).unwrap();
    assert_eq!(
        json_ok(run(root, &["clip", "list", "--json"]))["clips"][0]["file"],
        "audio/loop.wav"
    );
    ok(run(root, &["undo"]));
    assert_eq!(
        json_ok(run(root, &["track", "list", "--json"]))["tracks"],
        serde_json::json!([])
    );
    assert_eq!(
        json_ok(run(root, &["clip", "list", "--json"]))["clips"],
        serde_json::json!([])
    );
    assert!(root.join("server/audio/loop.wav").is_file());
}

#[test]
fn save_as_bundles_referenced_audio_without_overwriting_conflicts() {
    let tmp = dirs();
    let root = tmp.path();
    let fixtures = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../ff-engine/tests/fixtures"
    ));
    let files = ["tone-mono.wav", "tone-stereo.flac"];
    ok(ff(root, "server", &["project", "new", "song.ffp"])
        .output()
        .unwrap());
    let _live = Live::start_with_project(root, Some("song.ffp"));
    for file in files {
        let source = fixtures.join(file);
        ok(run(root, &["audio", "import", source.to_str().unwrap()]));
    }
    let status = || json_ok(run(root, &["status", "--json"]));
    let before = status();
    assert_eq!(before["dirty"], true);
    fails(
        run(root, &["save", "../server/audio/tone-mono.wav"]),
        "audio/tone-mono.wav already exists in the new folder with different contents.",
    );
    let target_audio = root.join("client/other/audio");
    fs::create_dir_all(&target_audio).unwrap();
    let conflict = target_audio.join(files[1]);
    fs::write(&conflict, b"keep me").unwrap();
    let save = || run(root, &["save", "other/song.ffp", "--json"]);
    let failure = save();
    assert_eq!(failure.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&failure.stderr).unwrap();
    assert_eq!(
        error["error"],
        serde_json::json!({
            "code": "audio_conflict",
            "message": "audio/tone-stereo.flac already exists in the new folder with different contents.",
            "hint": "Move it away or save into an empty folder."
        })
    );
    assert_eq!(fs::read(&conflict).unwrap(), b"keep me");
    assert!(!target_audio.join(files[0]).exists());
    assert!(!root.join("client/other/song.ffp").exists());
    assert_eq!(status(), before);

    fs::remove_file(conflict).unwrap();
    assert_eq!(json_ok(save())["copied"], 2);
    assert_eq!(status()["dirty"], false);
    assert_eq!(
        status()["project_path"],
        root.join("client/other/song.ffp").to_str().unwrap()
    );
    assert_eq!(json_ok(run(root, &["save", "--json"]))["copied"], 0);
    fs::remove_dir_all(root.join("server")).unwrap();
    for file in files {
        assert_eq!(
            fs::read(target_audio.join(file)).unwrap(),
            fs::read(fixtures.join(file)).unwrap()
        );
    }
    let rows = json_ok(run(root, &["audio", "list", "--json"]));
    assert_eq!(rows["files"][0]["status"], "ok");
    assert_eq!(rows["files"][1]["status"], "ok");
    ok(run(root, &["-p", "other/song.ffp", "render", "out.wav"]));

    let next_audio = root.join("client/next/audio");
    fs::create_dir_all(&next_audio).unwrap();
    fs::copy(target_audio.join(files[0]), next_audio.join(files[0])).unwrap();
    assert_eq!(
        ok(run(root, &["save", "next/song.ffp"])),
        b"Saved song.ffp (copied 1 audio file).\n"
    );
    fs::remove_file(next_audio.join(files[1])).unwrap();
    assert_eq!(
        json_ok(run(root, &["save", "partial/song.ffp", "--json"]))["copied"],
        1
    );
    let rows = json_ok(run(root, &["audio", "list", "--json"]));
    assert_eq!(rows["files"][1]["status"], "missing");
}

#[test]
fn failed_save_as_removes_only_audio_directories_it_created() {
    let tmp = dirs();
    let root = tmp.path();
    let source = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../ff-engine/tests/fixtures/tone-mono.wav"
    );
    ok(ff(root, "server", &["project", "new", "song.ffp"])
        .output()
        .unwrap());
    let _live = Live::start_with_project(root, Some("song.ffp"));
    ok(run(root, &["audio", "import", source]));
    let status = || json_ok(run(root, &["status", "--json"]));
    let before = status();
    let bad = root.join("client/bad");
    fs::create_dir_all(bad.join("song.ffp")).unwrap();
    let audio = bad.join("audio");
    let save = || run(root, &["save", "bad/song.ffp"]);

    fails(save(), "could not save");
    assert!(!audio.exists(), "failed save left a new audio directory");
    assert_eq!(status(), before);

    fs::create_dir(&audio).unwrap();
    fails(save(), "could not save");
    assert_eq!(fs::read_dir(audio).unwrap().count(), 0);
    assert_eq!(status(), before);
    assert!(bad.join("song.ffp").is_dir());
}

#[test]
fn live_import_requires_a_saved_project() {
    let tmp = dirs();
    let root = tmp.path();
    let _live = Live::start_with_project(root, None);
    let failed = run(root, &["audio", "import", "missing.wav", "--json"]);
    assert_eq!(failed.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&failed.stderr).unwrap();
    assert_eq!(error["error"]["code"], "project_unsaved");
    assert!(!root.join("server/audio").exists());
}

#[test]
fn audio_info_resolves_relative_paths_on_the_client() {
    let tmp = dirs();
    let root = tmp.path();
    fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../ff-engine/tests/fixtures/tone-mono.wav"
        ),
        root.join("client/tone.wav"),
    )
    .unwrap();
    let _live = Live::start(root);
    let info = json_ok(run(root, &["audio", "info", "tone.wav", "--json"]));
    assert_eq!(info["file"], "tone.wav");
    assert_eq!(info["format"], "wav");
    assert_eq!(info["rate"], 44_100);
}

#[test]
fn project_load_reports_a_missing_field_once() {
    let tmp = dirs();
    let root = tmp.path();
    fs::write(
        root.join("client/bad.ffp"),
        r#"{
            "format":"fast-forward", "format_version":2, "name":"song", "tempo":120,
            "loop":{"enabled":false,"start":0,"end":4},
            "master":{"volume_db":0.0,"limiter":true},
            "tracks":[{"id":"t1","name":"lead","kind":"notes","volume_db":0,"muted":false,"pan":0.0,"soloed":false,"sends":[],"automation":[],
                       "clips":[{"id":"c1","start":0,"loops":1,"audio":null,"notes":[]}]}],
            "returns":[], "next_id":{"track":2,"note":1,"clip":2,"return":1}
        }"#,
    )
    .unwrap();

    let _live = Live::start(root);
    for args in [&["-p", "bad.ffp", "state"][..], &["open", "bad.ffp"]] {
        let text = run(root, args);
        assert_eq!(text.status.code(), Some(1));
        let text = String::from_utf8(text.stderr).unwrap();

        let json_args = [args, &["--json"]].concat();
        let json = run(root, &json_args);
        assert_eq!(json.status.code(), Some(1));
        let json: Value = serde_json::from_slice(&json.stderr).unwrap();
        assert_eq!(json["error"]["code"], "cli_error");

        for message in [&text, json["error"]["message"].as_str().unwrap()] {
            assert!(message.contains("could not load "), "{message}");
            assert!(message.contains("invalid project JSON: "), "{message}");
            assert_eq!(
                message.matches("missing field `length`").count(),
                1,
                "{message}"
            );
        }
    }
}

#[test]
fn history_and_caller_paths_work_while_serving() {
    let tmp = dirs();
    let root = tmp.path();
    fails(
        run(root, &["state"]),
        "Fast Forward is not running. Start it with fast-forward serve, or pass -p FILE to edit a project file.",
    );
    let commands = json_ok(run(root, &["commands", "--json"]));
    let specs = commands["commands"].as_array().unwrap();
    assert!(
        specs
            .iter()
            .any(|spec| spec["name"] == "undo" && spec["needs_app"] == true)
    );
    let mut live = Live::start_with_project(root, None);
    fails(run(root, &["save"]), "Pass a path");
    ok(run(root, &["track", "rename", "t1", "lead"]));
    let note = json_ok(run(root, &["note", "add", "t1", "C4", "0", "1", "--json"]));
    let state = || json_ok(run(root, &["state", "--json"]));
    let status = || json_ok(run(root, &["status", "--json"]));
    assert_eq!(
        state()["tracks"][0]["clips"][0]["notes"][0]["id"],
        note["note"]
    );
    ok(run(root, &["undo"]));
    assert_eq!(state()["tracks"][0]["clips"], serde_json::json!([]));
    ok(run(root, &["redo"]));
    assert_eq!(
        state()["tracks"][0]["clips"][0]["notes"][0]["id"],
        note["note"]
    );
    ok(run(root, &["undo"]));
    ok(run(root, &["undo"]));
    fails(run(root, &["undo"]), "nothing to undo");
    ok(run(root, &["redo"]));
    ok(run(root, &["redo"]));
    assert_eq!(json_ok(apply_note_batch(root).unwrap())["applied"], 10);
    let note_count = || {
        state()["tracks"][0]["clips"][0]["notes"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(note_count(), 11);
    ok(run(root, &["undo"]));
    assert_eq!(note_count(), 1);
    assert_eq!(status()["dirty"], true);
    fails(run(root, &["quit"]), "--force");
    fails(run(root, &["open", "song.ffp"]), "--discard");
    ok(run(root, &["track", "add", "percussion"]));
    ok(run(root, &["save", "song.ffp"]));
    assert_eq!(status()["dirty"], false);
    assert_eq!(
        status()["project_path"],
        root.join("client/song.ffp").to_str().unwrap()
    );
    let saved = json_ok(run(root, &["-p", "song.ffp", "state", "--json"]));
    assert_eq!(saved["tracks"], state()["tracks"]);
    fails(
        run(root, &["-p", "song.ffp", "track", "add", "x"]),
        "song.ffp is open in the running app. Drop -p to edit it live.",
    );
    project::save_empty(&root.join("client/other.ffp"));
    ok(run(root, &["-p", "other.ffp", "track", "add", "x"]));
    let state_text = ok(run(root, &["state"]));
    assert_eq!(
        state_text,
        b"Untitled at 120 BPM\nt1  lead        1 clips  1 notes\nt2  Audio       0 clips  0 notes\nt3  percussion  0 clips  0 notes\n"
    );
    assert_eq!(ok(run(root, &["-p", "song.ffp", "state"])), state_text);
    for args in [
        &["track", "list"][..],
        &["note", "list", "t1"],
        &["measure", "--json"],
        &["measure"],
        &["patch", "list", "--json"],
        &["patch", "show", "init", "--json"],
    ] {
        let mut headless = vec!["-p", "song.ffp"];
        headless.extend_from_slice(args);
        assert_eq!(ok(run(root, &headless)), ok(run(root, args)));
    }
    assert_eq!(
        json_ok(run(root, &["render", "out.wav", "--json"]))["file"],
        "out.wav"
    );
    assert_eq!(
        &fs::read(root.join("client/out.wav")).unwrap()[..4],
        b"RIFF"
    );
    ok(run(root, &["patch", "export", "init", "init.json"]));
    assert!(root.join("client/init.json").is_file());
    ok(run(root, &["patch", "import", "init.json", "--as", "warm"]));
    ok(run(root, &["open", "other.ffp", "--discard"]));
    assert_eq!(state()["tracks"][0]["name"], "x");
    ok(run(root, &["track", "add", "y"]));
    ok(run(root, &["quit", "--force"]));
    assert!(live.0.wait().unwrap().success());
    assert!(!root.join("run/fast-forward/ff.sock").exists());
}

#[test]
fn clip_add_is_visible_over_the_socket_and_undo_removes_it() {
    let tmp = dirs();
    let root = tmp.path();
    let _live = Live::start(root);
    ok(run(root, &["track", "add", "lead"]));
    let reply = json_ok(run(root, &["clip", "add", "t1", "8", "4", "--json"]));
    assert_eq!(reply, serde_json::json!({"clip": "c1"}));
    let state = || json_ok(run(root, &["state", "--json"]));
    assert_eq!(state()["tracks"][0]["clips"][0]["id"], "c1");
    let list = || json_ok(run(root, &["clip", "list", "--json"]));
    assert_eq!(
        list(),
        serde_json::json!({"clips": [
            {"id": "c1", "track": "t1", "start": 8.0, "length": 4.0, "span": 4.0, "loops": 1, "end": 12.0, "notes": 0, "muted": false}
        ]})
    );
    ok(run(root, &["undo"]));
    assert_eq!(state()["tracks"][0]["clips"], serde_json::json!([]));
    assert_eq!(list(), serde_json::json!({"clips": []}));
}

#[test]
fn singleton_private_socket_recovers_after_sigkill() {
    let tmp = dirs();
    let root = tmp.path();
    let mut live = Live::start(root);
    let directory = root.join("run/fast-forward");
    let socket = directory.join("ff.sock");
    for (path, mode) in [(&directory, 0o700), (&socket, 0o600)] {
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            mode
        );
    }
    fails(
        run(root, &["serve"]),
        &format!("Fast Forward is already running (pid {}).", live.0.id()),
    );
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o755)).unwrap();
    fails(run(root, &["status"]), "with mode 0700");
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
    live.0.kill().unwrap();
    live.0.wait().unwrap();
    assert!(socket.exists());
    let mut restarted = Live::start(root);
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..50 {
                    ok(run(root, &["track", "add", "lead"]));
                }
            });
        }
    });
    assert_eq!(json_ok(run(root, &["status", "--json"]))["revision"], 200);
    ok(run(root, &["save", "concurrent.ffp"]));
    ok(run(root, &["quit"]));
    assert!(restarted.0.wait().unwrap().success());
    let state = json_ok(run(root, &["-p", "concurrent.ffp", "state", "--json"]));
    assert_eq!(state["tracks"].as_array().unwrap().len(), 200);
}
