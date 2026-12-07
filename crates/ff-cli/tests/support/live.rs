//! Shared headless session fixture for CLI integration tests.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

#[path = "live/server.rs"]
mod server;

pub(super) use server::Live;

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

impl Live {
    /// Start from a deliberately empty saved project for tests that build their own layout.
    pub(super) fn start(root: &Path) -> Self {
        project::save_empty(&root.join("server/Untitled.ffp"));
        Self::start_with_project(root, Some("Untitled.ffp"))
    }

    pub(super) fn start_with_project(root: &Path, project: Option<&str>) -> Self {
        let mut command = ff(root, "server", &["serve", "--no-audio", "--no-midi"]);
        command.args(project);
        Self::spawn(command, &root.join("run"))
    }
}
