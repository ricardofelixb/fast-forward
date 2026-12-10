//! Controller host commands work without a project, session or privilege helper.
#![forbid(unsafe_code)]

use std::path::Path;

use serde_json::{Value, json};
use tempfile::tempdir;

#[path = "support/home.rs"]
mod home;

const BIN: &str = env!("CARGO_BIN_EXE_fast-forward");
const RULE: &str = include_str!("../../ff-kontrol/udev/70-fast-forward-komplete-kontrol.rules");
const RULE_PATH: &str = "/etc/udev/rules.d/70-fast-forward-komplete-kontrol.rules";

fn run(dir: &Path, args: &[&str]) -> Vec<u8> {
    let output = home::command_in_home(BIN, dir)
        .env("PATH", dir)
        .args(args)
        .output()
        .expect("run fast-forward");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn prints_exactly_the_udev_rule() {
    let temp = tempdir().unwrap();
    let args = ["controller", "setup", "--print"];
    assert_eq!(run(temp.path(), &args), RULE.as_bytes());
    let data: Value =
        serde_json::from_slice(&run(temp.path(), &[&args[..], &["--json"]].concat())).unwrap();
    assert_eq!(data, json!({"rule": RULE_PATH, "text": RULE}));
}

#[test]
fn status_reports_the_host_even_with_a_project_argument() {
    let temp = tempdir().unwrap();
    let args = ["controller", "status", "--json"];
    for prefix in [&[][..], &["-p", "missing.ffp"][..]] {
        let data: Value =
            serde_json::from_slice(&run(temp.path(), &[prefix, &args].concat())).unwrap();
        assert!(data["rule_installed"].is_boolean());
        assert!(data["devices"].is_array());
    }
}
