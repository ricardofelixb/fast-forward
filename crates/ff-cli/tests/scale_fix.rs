//! Scale diagnosis is read-only; fixes use the normal live edit history.
#![forbid(unsafe_code)]

use std::{io::Write, path::Path, process::Stdio};

use serde_json::{Value, json};

#[path = "support/live.rs"]
mod live;

const FIX_LEAD: &str = "{\"cmd\":\"scale fix\",\"args\":{\"track\":\"t1\"}}\n";
const FIX_BASS: &str = "{\"cmd\":\"scale fix\",\"args\":{\"track\":\"t2\"}}\n";

#[test]
fn check_and_fix_agree_on_disk_and_live() {
    for live_session in [false, true] {
        let temp = live::dirs();
        let root = temp.path();
        let _server = if live_session {
            Some(live::Live::start(root))
        } else {
            live::project::save_empty(&root.join("client/song.ffp"));
            None
        };
        let run = |args: &[&str]| {
            if live_session {
                live::run(root, args)
            } else {
                live::run(root, &[&["-p", "song.ffp"], args].concat())
            }
        };
        let success = |args: &[&str]| {
            let output = run(args);
            assert!(
                output.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            output.stdout
        };
        let json = |args: &[&str]| -> Value {
            serde_json::from_slice(&success(&[args, &["--json"]].concat())).unwrap()
        };
        let error = |args: &[&str]| -> Value {
            let output = run(&[args, &["--json"]].concat());
            assert!(!output.status.success());
            serde_json::from_slice::<Value>(&output.stderr).unwrap()["error"].clone()
        };
        assert_eq!(
            error(&["scale", "check"]),
            json!({
                "code": "no_scale", "message": "The song has no scale.",
                "hint": "fast-forward scale set D minor"
            })
        );
        for command in [
            "scale set D minor",
            "track add Lead",
            "track add Bass",
            "kit new beats",
            "track add Drums --patch beats",
            "track add Audio --audio",
            "note add t1 E3 0 1",
            "note add t1 D#3 3.5 0.5",
            "note add t1 G#3 2 1",
        ] {
            json(&command.split_whitespace().collect::<Vec<_>>());
        }
        let state = success(&["state", "--json"]);
        assert_eq!(
            json(&["scale", "check"]),
            json!({
                "scale": {"root": "D", "mode": "minor", "name": "D minor"},
                "tracks": [{"track": "t1", "notes": 3, "off_scale": [
                    {"note": "n3", "clip": "c1", "pitch": "G#3", "start": 2.0, "length": 1.0, "down": "G3", "up": "A3"},
                    {"note": "n2", "clip": "c1", "pitch": "D#3", "start": 3.5, "length": 0.5, "down": "D3", "up": "E3"}
                ]}, {"track": "t2", "notes": 0, "off_scale": []}],
                "skipped": [{"track": "t3", "reason": "kit"}]
            })
        );
        let text = String::from_utf8(success(&["scale", "check"])).unwrap();
        assert!(
            text.lines()
                .any(|line| line.contains("n2") && line.contains("D#3"))
        );
        assert!(text.lines().any(|line| line == "t2: no off-scale notes"));
        assert_unpitched_tracks_are_refused(error);
        assert_eq!(success(&["state", "--json"]), state);
        assert_eq!(
            json(&["scale", "fix", "t1", "n2"]),
            json!({
                "track": "t1", "round": "down", "fixed": [{"note": "n2", "from": "D#3", "to": "D3"}], "kept": []
            })
        );
        let remaining = json(&["scale", "check", "t1"]);
        assert_eq!(
            remaining["tracks"][0]["off_scale"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(remaining["tracks"][0]["off_scale"][0]["note"], "n3");
        assert_eq!(
            json(&["scale", "fix", "t1", "--round", "up"]),
            json!({
                "track": "t1", "round": "up", "fixed": [{"note": "n3", "from": "G#3", "to": "A3"}], "kept": []
            })
        );
        assert_eq!(
            json(&["scale", "check", "t1"])["tracks"][0]["off_scale"],
            json!([])
        );
    }
}

fn assert_unpitched_tracks_are_refused(error: impl Fn(&[&str]) -> Value) {
    for command in ["check", "fix"] {
        assert_eq!(error(&["scale", command, "t3"])["code"], "not_pitched");
        let audio = error(&["scale", command, "t4"]);
        assert_eq!(audio["code"], "not_pitched");
        assert_eq!(audio["hint"], "Use fast-forward scale detect for audio.");
    }
}

fn batch(root: &Path, input: &str) -> std::process::Output {
    let mut child = live::ff(root, "client", &["batch", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("batch starts");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(input.as_bytes())
        .expect("send batch");
    child.wait_with_output().expect("batch exits")
}

#[test]
fn live_batch_fixes_the_song_in_one_step_and_rolls_back_on_error() {
    let temp = live::dirs();
    let root = temp.path();
    let _server = live::Live::start(root);
    let run = |args: &[&str]| -> Value {
        let output = live::run(root, &[args, &["--json"]].concat());
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    };
    for command in [
        "scale set C major",
        "track add Lead",
        "track add Bass",
        "note add t1 C#4 0 1",
        "note add t2 F#3 0 1",
    ] {
        run(&command.split_whitespace().collect::<Vec<_>>());
    }
    let project = || {
        let mut state = run(&["state"]);
        state.as_object_mut().unwrap().remove("revision");
        state
    };
    let before = project();
    let depth = run(&["status"])["undo_depth"].as_u64().unwrap();
    run(&["scale", "fix", "t1"]);
    run(&["scale", "fix", "t2"]);
    assert_eq!(run(&["status"])["undo_depth"], depth + 2);
    run(&["undo"]);
    assert_ne!(project(), before);
    run(&["undo"]);
    assert_eq!(project(), before);

    let before_rejection = run(&["state"]);
    let rejected = batch(root, &format!("{FIX_LEAD}{FIX_LEAD}"));
    assert!(!rejected.status.success());
    let reply: Value = serde_json::from_slice(&rejected.stderr).unwrap();
    assert_eq!(reply["error"]["code"], "nothing_to_fix");
    assert_eq!(run(&["state"]), before_rejection);
    assert_eq!(run(&["status"])["undo_depth"], depth);

    let add = "{\"cmd\":\"note add\",\"args\":{\"track\":\"t1\",\"pitch\":\"C4\",\"start\":1,\"length\":1}}\n";
    let output = batch(root, &format!("{FIX_LEAD}{FIX_BASS}{add}"));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["applied"],
        3
    );
    assert_eq!(run(&["status"])["undo_depth"], depth + 1);
    run(&["undo"]);
    assert_eq!(project(), before);
}
