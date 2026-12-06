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
    cmd.current_dir(dir).env("XDG_RUNTIME_DIR", dir).args(args);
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
    let mut server = Server(
        ff(dir, &["serve", "song.ffp", "--no-audio", "--no-midi"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while !run(dir, &["status", "--json"]).status.success() {
        assert!(
            server.0.try_wait().unwrap().is_none(),
            "serve exited before readiness"
        );
        assert!(Instant::now() < deadline, "serve did not start");
        thread::sleep(Duration::from_millis(10));
    }
    ok(run(dir, &["track", "add", "lead"]));
    ok(run(dir, &["kit", "new", "beats"]));
    assert!(error(run(dir, &["kit", "audition", "beats"])).contains("has no pads"));
    ok(run(
        dir,
        &["kit", "pad", "set", "beats", "C2", "factory:init"],
    ));
    let status = || -> Value {
        serde_json::from_slice(&ok(run(dir, &["status", "--json"]))).expect("JSON status")
    };
    let before = status();
    assert_eq!(
        ok(run(dir, &["patch", "audition", "warm-pad"])),
        b"Playing warm-pad.\n"
    );
    let audition = |id, flags: &[&str]| -> Value {
        let args = [&["patch", "audition", id, "--json"][..], flags].concat();
        serde_json::from_slice(&ok(run(dir, &args))).expect("JSON audition result")
    };
    for id in ["init", "factory:init"] {
        assert_eq!(
            audition(id, &[]),
            json!({"command":"patch audition", "patch":id, "pitch":60, "vel":100, "length":1.0})
        );
    }
    assert_eq!(
        audition(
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
        unknown.contains("init") && unknown.contains("warm-pad"),
        "{unknown}"
    );
}
