//! A headless session and its saved project agree about volume automation.
#![forbid(unsafe_code)]

use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use serde_json::{Value, json};

fn ff(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
    command.current_dir(dir).env("XDG_RUNTIME_DIR", dir);
    command
}

fn run(dir: &Path, mode: &[&str], args: &[&str]) -> Value {
    let output = ff(dir)
        .args(mode)
        .args(args)
        .arg("--json")
        .output()
        .expect("ff starts");
    assert!(
        output.status.success(),
        "{mode:?} {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("ff writes JSON")
}

struct Server(Child);

impl Server {
    fn start(dir: &Path) -> Self {
        let mut server = Self(
            ff(dir)
                .args(["serve", "song.ffp", "--no-audio", "--no-midi"])
                .stdout(Stdio::piped())
                .spawn()
                .expect("serve starts"),
        );
        let stdout = server.0.stdout.take().expect("serve pipes readiness");
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let _sent = send.send(BufReader::new(stdout).lines().next());
        });
        let line = receive
            .recv_timeout(Duration::from_secs(5))
            .expect("serve announces readiness")
            .expect("serve produced a line")
            .expect("read serve readiness");
        assert!(line.starts_with("listening "));
        server
    }

    fn quit(mut self, dir: &Path) {
        run(dir, &[], &["quit"]);
        assert!(self.0.wait().expect("serve exits").success());
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

#[test]
fn volume_lane_uses_live_history_and_survives_save_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let disk = |args: &[&str]| run(dir, &["-p", "song.ffp"], args);
    let live = |args: &[&str]| run(dir, &[], args);
    disk(&["project", "new", "song.ffp"]);
    disk(&["track", "add", "lead"]);
    disk(&["note", "add", "t1", "C4", "0", "2"]);
    let server = Server::start(dir);
    let measure = ["measure", "--track", "t1", "--tail", "0"];
    let dry = live(&measure);
    assert_eq!(live(&["status"])["dirty"], false);

    live(&["automation", "set", "t1", "volume", "0", "0"]);
    live(&["save"]);
    assert_eq!(live(&["status"])["dirty"], false);
    live(&["automation", "set", "t1", "volume", "32", "-60"]);
    assert_eq!(live(&["status"])["dirty"], true);
    let list = ["automation", "list", "t1"];
    let points = |list: &Value| list["tracks"][0]["lanes"][0]["points"].clone();
    let lane = live(&list);
    assert_eq!(
        points(&lane),
        json!([{"beat": 0.0, "value": 0.0}, {"beat": 32.0, "value": -60.0}])
    );

    live(&["undo"]);
    assert_eq!(points(&live(&list)), json!([{"beat": 0.0, "value": 0.0}]));
    assert_eq!(live(&measure), dry);
    live(&["redo"]);
    assert_eq!(live(&list), lane);
    let faded = live(&measure);
    assert!(faded["rms_dbfs"].as_f64().unwrap() < dry["rms_dbfs"].as_f64().unwrap());

    live(&["save"]);
    assert_eq!(live(&["status"])["dirty"], false);
    assert_eq!(disk(&list), lane);
    assert_eq!(disk(&measure), faded);
    server.quit(dir);

    let reopened = Server::start(dir);
    assert_eq!(live(&list), lane);
    reopened.quit(dir);
}
