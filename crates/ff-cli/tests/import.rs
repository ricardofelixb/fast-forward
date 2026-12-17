//! Exercise standalone Live conversion through the installed-like executable.

use std::{fs, os::unix::fs::PermissionsExt, path::Path};

use serde_json::Value;
use tempfile::tempdir;

#[path = "support/home.rs"]
mod home;

const BIN: &str = env!("CARGO_BIN_EXE_fast-forward");

fn live_set(tracks: &str) -> String {
    format!(
        r#"<Ableton MinorVersion="11.0"><LiveSet><Tracks>{tracks}</Tracks><MasterTrack Id="0"/></LiveSet></Ableton>"#
    )
}

fn json_file(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn import_uses_embedded_modules_and_its_own_binary_away_from_checkout() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let bin = root.join("installed bin/fast-forward");
    fs::create_dir(bin.parent().unwrap()).unwrap();
    fs::copy(BIN, &bin).unwrap();
    let wrong_bin = root.join("wrong bin");
    fs::create_dir(&wrong_bin).unwrap();
    let wrong = wrong_bin.join("fast-forward");
    fs::write(&wrong, "#!/bin/sh\nexit 42\n").unwrap();
    fs::set_permissions(&wrong, fs::Permissions::from_mode(0o700)).unwrap();
    let path = std::env::join_paths(
        [wrong_bin]
            .into_iter()
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    for dir in [root.to_path_buf(), root.join("wrong modules")] {
        fs::create_dir_all(&dir).unwrap();
        for name in ["als2ffp_automation.py", "json.py"] {
            fs::write(dir.join(name), "raise RuntimeError('wrong module')\n").unwrap();
        }
    }
    fs::create_dir(root.join("Live Project")).unwrap();
    let set = root.join("Live Project/My Set.als");
    let source = live_set(r#"<MidiTrack Id="42"/>"#);
    fs::write(&set, &source).unwrap();
    fs::write(root.join("my patches.json"), r#"{"42":"init"}"#).unwrap();
    let run = |args: &[&str]| {
        home::command_in_home(&bin, root)
            .env("PATH", &path)
            .env("PYTHONPATH", root.join("wrong modules"))
            .env("FAST_FORWARD", &wrong)
            .args(args)
            .output()
            .unwrap()
    };
    let output = run(&[
        "import",
        "ableton",
        "Live Project/My Set.als",
        "--out",
        "new projects",
        "--patch-map",
        "my patches.json",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "{output:?}\n{}",
        fs::read_to_string(root.join("new projects/My Set.manifest.json")).unwrap_or_default()
    );
    assert!(output.stderr.is_empty());
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["project"], "new projects/My Set.ffp");
    assert_eq!(reply["manifest"], "new projects/My Set.manifest.json");
    assert_eq!(reply["loss"]["silent_instruments"], 0);
    let state = run(&["-p", "new projects/My Set.ffp", "state", "--json"]);
    assert!(state.status.success(), "{state:?}");
    let state: Value = serde_json::from_slice(&state.stdout).unwrap();
    assert_eq!(state["tracks"][0]["patch"], "init");
    let report = json_file(&root.join("new projects/My Set.manifest.json"));
    assert_eq!(report["status"], "converted");
    assert_eq!(report["tracks"][0]["source_track_id"], "42");
    assert_eq!(fs::read_to_string(set).unwrap(), source);
}
