//! Song scale edits and project state on disk and in a headless session.
#![forbid(unsafe_code)]

use serde_json::{Value, json};

#[path = "support/live.rs"]
mod live;

#[test]
fn scale_edits_and_state_agree_on_disk_and_live() {
    for live_session in [false, true] {
        let temp = live::dirs();
        let root = temp.path();
        let _live = if live_session {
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
            String::from_utf8(output.stdout).expect("CLI output is UTF-8")
        };
        let json = |args: &[&str]| -> Value {
            serde_json::from_str(&success(&[args, &["--json"]].concat()))
                .expect("CLI returned JSON")
        };

        assert_eq!(
            json(&["scale", "set", "Eb", "major"]),
            json!({"scale": {
                "root": "Eb", "mode": "major", "name": "Eb major",
                "notes": ["D#", "F", "G", "G#", "A#", "C", "D"],
            }})
        );
        let state = json(&["state"]);
        assert_eq!(state["scale"], json!({"root": "Eb", "mode": "major"}));
        assert!(
            success(&["state"])
                .lines()
                .nth(1)
                .is_some_and(|line| line == "Scale: Eb major")
        );

        let invalid = run(&["scale", "set", "H", "major", "--json"]);
        assert_eq!(invalid.status.code(), Some(1));
        assert_eq!(invalid.stdout.as_slice(), b"");
        let error: Value = serde_json::from_slice(&invalid.stderr).unwrap();
        assert_eq!(error["error"]["code"], "invalid_argument");
        assert!(
            error["error"]["message"]
                .as_str()
                .unwrap()
                .starts_with("invalid root: expected one of C, C#, Db")
        );
        assert_eq!(json(&["state"]), state);

        assert_eq!(json(&["scale", "clear"]), json!({"scale": null}));
        assert!(json(&["state"]).get("scale").is_none());
        assert!(!success(&["state"]).contains("Scale:"));
        assert_eq!(
            success(&["scale", "set", "D", "minor"]),
            "Scale: D minor (D E F G A A# C)\n"
        );
        assert_eq!(success(&["scale", "clear"]), "Scale: none\n");
    }
}
