//! The bundled skill can be read without a session or project.
#![forbid(unsafe_code)]

use std::{fs, path::Path, process::Command};

use tempfile::tempdir;

fn ff(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
    command
        .current_dir(root)
        .env("HOME", root.join("home"))
        .env("XDG_RUNTIME_DIR", root.join("run"))
        .args(args);
    command
}

fn run(root: &Path, args: &[&str]) -> String {
    let output = ff(root, args).output().expect("run ff");
    assert!(
        output.status.success(),
        "ff {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("CLI output is UTF-8")
}

#[test]
fn skill_print_without_a_project_or_session() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("run")).unwrap();

    let output = run(root, &["skill"]);
    assert!(output.starts_with("---\nname: fast-forward\n"));
}
