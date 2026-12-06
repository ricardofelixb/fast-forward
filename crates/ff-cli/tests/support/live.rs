//! Shared headless session fixture for CLI integration tests.

use std::{
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Output, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

pub(super) fn ff(root: &Path, cwd: &str, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ff"));
    cmd.current_dir(root.join(cwd))
        .env("XDG_RUNTIME_DIR", root.join("run"))
        .args(args);
    cmd
}

pub(super) fn run(root: &Path, args: &[&str]) -> Output {
    ff(root, "client", args).output().expect("ff starts")
}

pub(super) fn dirs() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("temp directory");
    for dir in ["run", "server", "client"] {
        fs::create_dir(root.path().join(dir)).expect("test subdirectory");
    }
    root
}

#[path = "project.rs"]
pub(super) mod project;

pub(super) struct Live(pub(super) Child);

impl Live {
    /// Start from a deliberately empty saved project for tests that build their own layout.
    pub(super) fn start(root: &Path) -> Self {
        project::save_empty(&root.join("server/Untitled.ffp"));
        Self::start_with_project(root, Some("Untitled.ffp"))
    }

    pub(super) fn start_with_project(root: &Path, project: Option<&str>) -> Self {
        let mut command = ff(root, "server", &["serve", "--no-audio", "--no-midi"]);
        command.args(project);
        let mut live = Self(
            command
                .stdout(Stdio::piped())
                .spawn()
                .expect("serve starts"),
        );
        let stdout = live.0.stdout.take().expect("serve pipes readiness");
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let _sent = send.send(BufReader::new(stdout).lines().next());
        });
        let listening = receive
            .recv_timeout(Duration::from_secs(5))
            .expect("serve announces readiness")
            .expect("serve produced a line")
            .expect("read serve readiness");
        assert_eq!(
            listening,
            format!(
                "listening {}",
                root.join("run/fast-forward/ff.sock").display()
            )
        );
        live
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}
