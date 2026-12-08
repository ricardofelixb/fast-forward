//! Run the CLI without access to the user's sound library or live session.

use std::{ffi::OsStr, path::Path, process::Command};

pub(super) fn command_in_home(bin: impl AsRef<OsStr>, dir: &Path) -> Command {
    let mut command = Command::new(bin);
    command
        .current_dir(dir)
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir)
        .env("XDG_RUNTIME_DIR", dir);
    command
}
