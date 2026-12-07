//! Drive a patch audition through the binary without opening audio or MIDI devices.
#![forbid(unsafe_code)]

use std::{
    fs,
    path::Path,
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

fn ff(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ff"));
    cmd.current_dir(dir)
        .env("XDG_RUNTIME_DIR", dir)
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir)
        .args(args);
    cmd
}

fn run(dir: &Path, args: &[&str]) -> Output {
    ff(dir, args).output().expect("the test binary can run")
}

fn ok(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn error(output: Output) -> String {
    assert!(!output.status.success());
    String::from_utf8(output.stderr).expect("CLI writes UTF-8")
}

fn serve(dir: &Path) -> Server {
    let mut server = Server(
        ff(dir, &["serve", "song.ffp", "--no-audio", "--no-midi"])
            .stdout(Stdio::null())
            .spawn()
            .expect("start a device-free session"),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while !run(dir, &["status", "--json"]).status.success() {
        assert!(
            server.0.try_wait().expect("check server").is_none(),
            "serve exited before readiness"
        );
        assert!(Instant::now() < deadline, "serve did not start");
        thread::sleep(Duration::from_millis(10));
    }
    server
}

fn json_output(dir: &Path, args: &[&str]) -> Value {
    serde_json::from_slice(&ok(run(dir, args))).expect("JSON command result")
}

fn audition(dir: &Path, id: &str, flags: &[&str]) -> Value {
    let args = [&["patch", "audition", id, "--json"][..], flags].concat();
    json_output(dir, &args)
}

#[test]
fn audition_requires_a_live_session_and_does_not_edit_it() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    ok(run(dir, &["project", "new", "song.ffp"]));
    assert!(
        error(run(dir, &["-p", "song.ffp", "patch", "audition", "init"]))
            .contains("patch audition only works in a running app. Drop -p to use it live.")
    );
    assert!(
        error(run(dir, &["-p", "song.ffp", "kit", "audition", "beats"]))
            .contains("kit audition only works in a running app. Drop -p to use it live.")
    );
    let no_session = error(run(dir, &["patch", "audition", "init"]));
    assert!(no_session.contains("running"), "{no_session}");

    let file = dir.join("song.ffp");
    let mut project: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    project["patches"] = json!([{ "name": "init", "blocks": [], "cables": [] }]);
    fs::write(file, project.to_string()).unwrap();
    let _server = serve(dir);
    ok(run(dir, &["kit", "new", "beats"]));
    assert!(error(run(dir, &["kit", "audition", "beats"])).contains("has no pads"));
    ok(run(
        dir,
        &["kit", "pad", "set", "beats", "C2", "factory:init"],
    ));
    let status = || json_output(dir, &["status", "--json"]);
    let before = status();
    assert_eq!(
        ok(run(dir, &["patch", "audition", "pad"])),
        b"Playing pad.\n"
    );
    for id in ["init", "factory:init"] {
        assert_eq!(
            audition(dir, id, &[]),
            json!({"command":"patch audition", "patch":id, "pitch":60, "vel":100, "length":1.0})
        );
    }
    assert_eq!(
        audition(
            dir,
            "factory:init",
            &["--pitch", "C3", "--vel", "42", "--length", "0.25"]
        ),
        json!({"command":"patch audition", "patch":"factory:init", "pitch":48, "vel":42, "length":0.25})
    );
    assert_eq!(
        ok(run(dir, &["kit", "audition", "beats"])),
        b"Playing beats.\n"
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&ok(run(
            dir,
            &["kit", "audition", "beats", "--pad", "C2", "--json"],
        )))
        .unwrap(),
        json!({"command":"kit audition", "kit":"beats", "pad":36})
    );
    assert!(
        error(run(dir, &["kit", "audition", "beats", "--pad", "0"]))
            .contains("has no pad at MIDI note 0")
    );
    assert!(error(run(dir, &["kit", "audition", "beats", "--pad", "128"])).contains("pitch"));
    let after = status();
    for field in ["revision", "undo_depth", "dirty"] {
        assert_eq!(before[field], after[field]);
    }
    assert_eq!(after["transport"]["playing"], false);
    let unknown = error(run(dir, &["patch", "audition", "nope"]));
    assert!(unknown.contains("unknown patch \"nope\""), "{unknown}");
    assert!(
        unknown.contains("init") && unknown.contains("pad"),
        "{unknown}"
    );
}

#[test]
fn kit_catalog_cli_auditions_listed_kit_ids_without_editing_or_playing() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("song.ffp"),
        include_bytes!("../../ff-core/tests/fixtures/kit-catalog.ffp"),
    )
    .unwrap();
    let _server = serve(dir);
    let before = json_output(dir, &["status", "--json"]);
    let state = json_output(dir, &["state", "--json"]);
    for id in ["factory:drums", "init"] {
        assert_eq!(
            audition(dir, id, &[]),
            json!({"command":"patch audition", "patch":id, "pad":null})
        );
        assert_eq!(
            audition(dir, id, &["--pitch", "36"]),
            json!({"command":"patch audition", "patch":id, "pad":36})
        );
        assert!(
            error(run(dir, &["patch", "audition", id, "--pitch", "0"]))
                .contains("has no pad at MIDI note 0")
        );
        for flags in [["--vel", "90"], ["--length", "1"], ["--track", "t1"]] {
            let args = [&["patch", "audition", id][..], &flags].concat();
            assert!(error(run(dir, &args)).contains("patch-only options"));
        }
    }
    assert_eq!(
        ok(run(dir, &["patch", "audition", "factory:drums"])),
        b"Playing factory:drums.\n"
    );
    assert_eq!(audition(dir, "drums", &[])["pitch"], 60);
    assert_eq!(audition(dir, "factory:init", &[])["pitch"], 60);
    assert_eq!(json_output(dir, &["state", "--json"]), state);
    assert_eq!(json_output(dir, &["status", "--json"]), before);
    ok(run(dir, &["kit", "new", "empty"]));
    assert!(error(run(dir, &["patch", "audition", "empty"])).contains("has no pads"));
}

#[test]
fn personal_sounds_preview_without_importing_into_the_live_song() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for file in ["source.ffp", "song.ffp"] {
        ok(run(dir, &["project", "new", file]));
    }
    let source = |args: &[&str]| ok(run(dir, &[&["-p", "source.ffp"][..], args].concat()));
    source(&["patch", "new", "my-kick", "--from", "kick"]);
    source(&["kit", "new", "my-kit"]);
    source(&["kit", "pad", "set", "my-kit", "36", "my-kick"]);
    source(&["patch", "export", "my-kick"]);
    source(&["kit", "export", "my-kit"]);

    let _server = serve(dir);
    let before = json_output(dir, &["status", "--json"]);
    let song = json_output(dir, &["state", "--json"]);
    assert_eq!(
        audition(dir, "library:my-kick", &["--pitch", "C2", "--track", "t1"]),
        json!({"command":"patch audition", "patch":"library:my-kick", "pitch":36, "vel":100, "length":1.0})
    );
    let kit = "library:my-kit";
    assert_eq!(
        audition(dir, kit, &["--pitch", "36"]),
        json!({"command":"patch audition", "patch":kit, "pad":36})
    );
    for (pad, flags) in [(None, &[][..]), (Some(36), &["--pad", "36"][..])] {
        let args = [&["kit", "audition", kit, "--json"][..], flags].concat();
        assert_eq!(
            json_output(dir, &args),
            json!({"command":"kit audition", "kit":kit, "pad":pad})
        );
    }
    assert!(
        error(run(dir, &["kit", "audition", kit, "--pad", "0"]))
            .contains("has no pad at MIDI note 0")
    );
    assert_eq!(json_output(dir, &["state", "--json"]), song);
    assert_eq!(json_output(dir, &["status", "--json"]), before);
}

#[test]
fn drum_audition_repeats_its_default_hit_and_respects_explicit_options() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    ok(run(dir, &["project", "new", "song.ffp"]));
    let _server = serve(dir);
    ok(run(dir, &["note", "add", "t1", "C8", "0", "1"]));
    let before = json_output(dir, &["status", "--json"]);
    let project = json_output(dir, &["state", "--json"]);
    let id = "factory:snare";
    let default = audition(dir, id, &["--track", "t1"]);
    assert_eq!(
        default,
        json!({
            "command":"patch audition", "patch":id, "pitch":50, "vel":100, "length":0.25
        })
    );
    assert_eq!(default, audition(dir, id, &[]));
    assert_eq!(
        audition(dir, id, &["--track", "t1", "--pitch", "C5"]),
        json!({"command":"patch audition", "patch":id, "pitch":72, "vel":100, "length":0.25})
    );
    assert_eq!(
        audition(dir, id, &["--vel", "82", "--length", "0.5"]),
        json!({"command":"patch audition", "patch":id, "pitch":50, "vel":82, "length":0.5})
    );
    assert_eq!(json_output(dir, &["state", "--json"]), project);
    let after = json_output(dir, &["status", "--json"]);
    for field in ["revision", "undo_depth", "redo_depth", "dirty"] {
        assert_eq!(after[field], before[field], "{field}");
    }
}
