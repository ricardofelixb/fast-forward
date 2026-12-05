//! Drive a patch audition through the binary without opening audio or MIDI devices.
#![forbid(unsafe_code)]

use std::{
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
    let no_session = error(run(dir, &["patch", "audition", "init"]));
    assert!(no_session.contains("running"), "{no_session}");

    let mut server = Server(
        ff(dir, &["serve", "--no-audio", "--no-midi"])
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
    let status = || -> Value {
        serde_json::from_slice(&ok(run(dir, &["status", "--json"]))).expect("JSON status")
    };
    let before = status();
    assert_eq!(
        ok(run(dir, &["patch", "audition", "warm-pad"])),
        b"Playing warm-pad.\n"
    );
    let response: Value = serde_json::from_slice(&ok(run(
        dir,
        &["patch", "audition", "warm-pad", "--pitch", "C3", "--json"],
    )))
    .unwrap();
    assert_eq!(
        response,
        json!({"command":"patch audition", "patch":"warm-pad"})
    );
    let after = status();
    for field in ["revision", "undo_depth"] {
        assert_eq!(before[field], after[field]);
    }
    let unknown = error(run(dir, &["patch", "audition", "nope"]));
    assert!(unknown.contains("unknown patch \"nope\""), "{unknown}");
    assert!(
        unknown.contains("init") && unknown.contains("warm-pad"),
        "{unknown}"
    );
}
