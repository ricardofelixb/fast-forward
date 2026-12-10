//! Exercise the generated plugin query through the CLI and session socket.
#![forbid(unsafe_code)]

use std::{fs, path::Path, process::Command};

use serde_json::{Value, json};

#[path = "support/home.rs"]
mod home;
#[path = "support/project.rs"]
mod project;
#[path = "support/live/server.rs"]
mod server;

fn cli(dir: &Path, home_dir: &str, search: &str) -> Command {
    let mut command = home::command_in_home(env!("CARGO_BIN_EXE_fast-forward"), dir);
    command
        .env("HOME", dir.join(home_dir))
        .env("CLAP_PATH", search)
        .env("FF_TEST_CLAP_SYSTEM_ROOT", dir.join("system"));
    command
}

fn list(mut command: Command, args: &[&str]) -> Value {
    let output = command
        .args(["plugin", "list", "--json"])
        .args(args)
        .output()
        .expect("CLI starts");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("plugin list returns JSON")
}

fn fixture_plugins() -> [Value; 2] {
    [
        json!({"id": "ff.effect", "name": "Fixture Effect", "vendor": "", "kinds": ["effect"]}),
        json!({"id": "ff.fixture", "name": "Fixture Synth", "vendor": "Fast Forward", "kinds": ["instrument"]}),
    ]
}

#[test]
fn lists_plugins_standalone_and_with_a_project() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    // Empty CLAP_PATH components must not scan the working directory.
    fs::write(dir.join("fixture.clap"), []).unwrap();
    assert_eq!(
        list(cli(dir, "home", ":missing::"), &[]),
        json!({"plugins": []})
    );

    fs::create_dir_all(dir.join("installed/nested")).unwrap();
    fs::write(dir.join("installed/nested/fixture.clap"), []).unwrap();
    project::save_empty(&dir.join("song.ffp"));
    let plugins = json!({"plugins": fixture_plugins()});
    for args in [&[][..], &["-p", "song.ffp"][..]] {
        assert_eq!(list(cli(dir, "home", ":installed::"), args), plugins);
    }
}

#[test]
fn filters_plugins_by_kind_and_shows_kinds_in_text() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let text = |search, args: &[&str]| {
        let output = cli(dir, "home", search)
            .args(["plugin", "list"])
            .args(args)
            .output()
            .expect("CLI starts");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    for (args, expected) in [
        (&[][..], "No CLAP plugins found.\n"),
        (&["--kind", "effect"][..], "No CLAP effects found.\n"),
        (
            &["--kind", "instrument"][..],
            "No CLAP instruments found.\n",
        ),
    ] {
        assert_eq!(text("missing", args), expected);
    }

    fs::create_dir(dir.join("installed")).unwrap();
    fs::write(dir.join("installed/fixture.clap"), []).unwrap();
    let [effect, instrument] = fixture_plugins();
    for (kind, plugin) in [("effect", effect), ("instrument", instrument)] {
        assert_eq!(
            list(cli(dir, "home", "installed"), &["--kind", kind]),
            json!({"plugins": [plugin]})
        );
    }
    let output = text("installed", &[]);
    let mut lines = output.lines();
    let effect = lines.next().unwrap();
    let instrument = lines.next().unwrap();
    assert!(effect.starts_with("ff.effect"));
    assert!(instrument.starts_with("ff.fixture"));
    assert!(effect.ends_with("  effect"));
    assert!(instrument.ends_with("  instrument"));
    assert!(lines.next().is_none());
}

#[test]
fn session_lists_its_own_catalog_and_keeps_it_for_later_queries() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let installed = dir.join("server-home/.clap");
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join("fixture.clap"), []).unwrap();
    let mut serve = cli(dir, "server-home", "");
    serve.args(["serve", "--no-audio", "--no-midi"]);
    let mut live = server::Live::spawn(serve, dir);

    let client = || cli(dir, "client-home", "");
    let plugins = json!({"plugins": fixture_plugins()});
    assert_eq!(list(client(), &[]), plugins);
    assert_eq!(
        list(client(), &["--kind", "effect"]),
        json!({"plugins": [fixture_plugins()[0]]})
    );
    fs::remove_file(installed.join("fixture.clap")).unwrap();
    assert_eq!(list(client(), &[]), plugins);
    assert!(client().args(["quit"]).output().unwrap().status.success());
    assert!(live.0.wait().unwrap().success());
}

#[test]
fn transport_reports_offline_only_instruments_in_text_and_json() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("song.ffp"),
        include_str!("../../ff-engine/tests/fixtures/plugin-track.ffp"),
    )
    .unwrap();
    let mut serve = cli(dir, "server-home", "");
    serve.args(["serve", "song.ffp", "--no-audio", "--no-midi"]);
    let mut live = server::Live::spawn(serve, dir);
    let client = || cli(dir, "client-home", "");
    let warning = "t1: live playback unavailable for CLAP \"ff.fixture\"; use render or measure.";
    for command in ["play", "record"] {
        let output = client().arg(command).output().unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stderr).unwrap().trim(),
            format!("warning: {warning}"),
            "{command}"
        );
        let output = client().args([command, "--json"]).output().unwrap();
        assert!(output.status.success());
        let data: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(data["warnings"], json!([warning]), "{command}");
    }
    for args in [
        &["stop"][..],
        &["track", "insert", "add", "t1", "compressor"],
        &[
            "track",
            "insert",
            "compressor",
            "t1",
            "i1",
            "--detector",
            "t2",
        ],
    ] {
        assert!(client().args(args).output().unwrap().status.success());
    }
    let output = client().args(["play", "--json"]).output().unwrap();
    assert!(output.status.success());
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        data["warnings"],
        json!([
            warning,
            "t2: live playback unavailable for CLAP \"ff.fixture.missing\"; use render or measure."
        ])
    );
    assert!(
        client()
            .args(["quit", "--force"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(live.0.wait().unwrap().success());
}
