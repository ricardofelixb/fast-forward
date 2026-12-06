//! Input channel assignments through disk edits and real IPC.
#![forbid(unsafe_code)]

#[path = "support/live.rs"]
mod live;

use std::{fs, io::Write, path::Path, process::Stdio};

use serde_json::{Value, json};

fn success(root: &Path, args: &[&str]) -> Vec<u8> {
    let output = live::run(root, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn read(root: &Path, args: &[&str]) -> Value {
    serde_json::from_slice(&success(root, args)).expect("query returns JSON")
}

#[test]
fn live_history_and_disk_edits_agree_and_failed_batch_is_atomic() {
    let temp = live::dirs();
    let root = temp.path();
    success(root, &["project", "new", "portable.ffp"]);
    success(root, &["-p", "portable.ffp", "track", "add", "keys"]);
    success(root, &["-p", "portable.ffp", "track", "input", "t1", "2"]);
    let disk = read(root, &["-p", "portable.ffp", "track", "list", "--json"]);
    assert_eq!(disk["tracks"][0]["input_channel"], 2);
    assert_eq!(
        read(root, &["-p", "portable.ffp", "state", "--json"])["tracks"][0]["input_channel"],
        2
    );
    let file = root.join("client/portable.ffp");
    let saved = fs::read(&file).unwrap();
    let rejected = live::run(
        root,
        &["-p", "portable.ffp", "track", "input", "t1", "-1", "--json"],
    );
    assert_eq!(rejected.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&rejected.stderr).unwrap();
    assert_eq!(error["error"]["code"], "invalid_argument");
    assert_eq!(fs::read(&file).unwrap(), saved);
    fs::copy(&file, root.join("server/live.ffp")).unwrap();
    let _session = live::Live::start(root);
    success(root, &["open", "../server/live.ffp"]);
    assert_eq!(read(root, &["track", "list", "--json"]), disk);
    let before = read(root, &["status", "--json"]);
    assert_eq!(before["dirty"], false);
    let mut child = live::ff(root, "client", &["batch", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.take().unwrap(),
        "{}\n{}",
        json!({"cmd":"track input","args":{"track":"t1","channel":"off"}}),
        json!({"cmd":"track input","args":{"track":"t9","channel":1}})
    )
    .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert!(error.to_string().contains("t9"), "{error}");
    assert_eq!(read(root, &["status", "--json"]), before);
    assert_eq!(read(root, &["track", "list", "--json"]), disk);
    success(root, &["track", "input", "t1", "off"]);
    assert_eq!(read(root, &["status", "--json"])["dirty"], true);
    assert!(
        read(root, &["track", "list", "--json"])["tracks"][0]
            .get("input_channel")
            .is_none()
    );
    success(root, &["undo"]);
    assert_eq!(read(root, &["track", "list", "--json"]), disk);
    success(root, &["redo"]);
    success(root, &["save"]);
    success(root, &["-p", "portable.ffp", "track", "input", "t1", "off"]);
    assert_eq!(
        fs::read(root.join("server/live.ffp")).unwrap(),
        fs::read(root.join("client/portable.ffp")).unwrap()
    );
}
