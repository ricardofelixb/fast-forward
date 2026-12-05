//! The startup choices of `ff open`, without opening a display.
#![forbid(unsafe_code)]

use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

fn ff(runtime: &Path) -> Command {
    let mut ff = Command::new(env!("CARGO_BIN_EXE_ff"));
    ff.env("XDG_RUNTIME_DIR", runtime);
    ff
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

#[test]
fn open_reports_the_running_session() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server(
        ff(dir.path())
            .args(["serve", "--no-audio", "--no-midi"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = server.0.stdout.take().unwrap();
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let _sent = send.send(BufReader::new(stdout).lines().next());
    });
    assert!(
        receive
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap()
            .unwrap()
            .starts_with("listening ")
    );
    let open = ff(dir.path()).arg("open").output().unwrap();
    assert!(
        open.status.success(),
        "{}",
        String::from_utf8_lossy(&open.stderr)
    );
    assert_eq!(
        String::from_utf8(open.stdout).unwrap(),
        format!("Fast Forward is already running (pid {}).\n", server.0.id())
    );
    let quit = ff(dir.path()).args(["quit", "--force"]).output().unwrap();
    assert!(quit.status.success());
    assert!(server.0.wait().unwrap().success());
}

#[cfg(not(feature = "ui"))]
#[test]
fn open_without_a_window_suggests_serve() {
    let dir = tempfile::tempdir().unwrap();
    let open = ff(dir.path()).arg("open").output().unwrap();
    assert_eq!(open.status.code(), Some(1));
    assert!(
        String::from_utf8(open.stderr)
            .unwrap()
            .contains("this ff was built without the window. Use ff serve.")
    );
}
