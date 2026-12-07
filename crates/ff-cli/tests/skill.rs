//! The bundled skill can be read without a session or project.
#![forbid(unsafe_code)]

use std::{fs, path::Path, process::Command};

use ff_core::Command as Operation;
use ff_engine::{Session, audio::AudioOptions};
use serde_json::Value;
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
    let version = run(root, &["--version"]);
    let version = version.trim_end().strip_prefix("ff ").unwrap();
    assert!(output.starts_with("---\nname: fast-forward\n"));
    assert_eq!(output.matches(version).count(), 2);
    assert!(!output.contains("{{"));
    assert!(output.lines().count() <= 100);
    let front_matter = output.split("---\n").nth(1).unwrap();
    assert!(front_matter.contains(&format!("metadata:\n  version: \"{version}\"\n")));
    let description = front_matter
        .lines()
        .find_map(|line| line.strip_prefix("description: "))
        .unwrap();
    assert!(!description.is_empty() && description.chars().count() < 1024);
}

#[test]
fn skill_print_ignores_the_project_file() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("song.ffp"), "not a project").unwrap();
    assert_eq!(
        run(root, &["-p", "song.ffp", "skill"]),
        run(root, &["skill"])
    );
}

fn manifest(root: &Path) -> Value {
    serde_json::from_str(&run(root, &["skill", "--json"])).expect("skill manifest is JSON")
}

#[test]
fn skill_print_json_contains_the_same_markdown_and_sorted_references() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let data = manifest(root);
    assert_eq!(data["name"], "fast-forward");
    assert_eq!(data["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(data["skill"], run(root, &["skill"]));
    let names: Vec<String> = serde_json::from_value(data["references"].clone()).unwrap();
    assert!(names.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn skill_print_unknown_reference_reports_available_names() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let mut args = vec!["skill", "--reference", "nope"];
    let text = ff(root, &args).output().unwrap();
    assert_eq!(text.status.code(), Some(1));
    assert!(text.stdout.is_empty());
    let text = String::from_utf8(text.stderr).unwrap();
    assert!(text.contains("nope"));

    args.push("--json");
    let output = ff(root, &args).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let data: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(data["error"]["code"], "unknown_reference");
    let hint = data["error"]["hint"].as_str().unwrap();
    assert!(text.contains(hint));

    let names: Vec<String> = serde_json::from_value(manifest(root)["references"].clone()).unwrap();
    if names.is_empty() {
        assert!(hint.contains("no bundled references"), "{hint}");
    }
    for name in names {
        assert!(hint.contains(&name), "{hint}");
    }
}

#[test]
fn skill_print_is_cataloged_as_a_query_without_an_app() {
    let tmp = tempdir().unwrap();
    let output = run(tmp.path(), &["commands", "--json"]);
    let data: Value = serde_json::from_str(&output).unwrap();
    let skill = data["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|command| command["name"] == "skill")
        .unwrap();
    assert_eq!(skill["kind"], "query");
    assert_eq!(skill["needs_app"], false);
}

#[test]
fn skill_print_is_not_a_project_snapshot_query() {
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let command = Operation::parse_text("skill", &[]).unwrap();
    let error = handle.execute(command.into()).result.unwrap_err();
    assert_eq!(error.message, "skill does not run on a project snapshot.");
}
