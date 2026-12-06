//! Run the screenshot window or CLI with writes confined to its private working directory.
#![forbid(unsafe_code)]

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode};

use landlock::{
    ABI, AccessFs, CompatLevel, Compatible, PathBeneath, PathFd, Ruleset, RulesetAttr,
    RulesetCreatedAttr, RulesetStatus,
};

fn confine_writes() -> Option<()> {
    // ABI 3 covers file truncation as well as writes, renames, and links.
    let write = AccessFs::from_write(ABI::V3);
    let root = PathFd::new(".").ok()?;
    let status = Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(write)
        .ok()?
        .create()
        .ok()?
        .no_new_privs(true)
        .add_rule(PathBeneath::new(root, write))
        .ok()?
        .restrict_self()
        .ok()?;
    matches!(status.ruleset, RulesetStatus::FullyEnforced).then_some(())
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1).peekable();
    let scene = args.next_if(|arg| arg == "--scene").is_some();
    let Some(program) = args.next() else {
        return ExitCode::FAILURE;
    };
    let mut command = Command::new(program);
    if scene {
        // Lex the line into argv. Never let a shell expand it.
        let Some(words) = args
            .next()
            .and_then(|line| shlex::bytes::split(line.as_bytes()))
            .filter(|words| !words.is_empty() && args.next().is_none())
        else {
            return ExitCode::FAILURE;
        };
        command.args(words.into_iter().map(OsString::from_vec));
    } else {
        command.args(args);
    }
    if confine_writes().is_none() {
        return ExitCode::FAILURE;
    }
    // Exec keeps the same PID, so the screenshot runner can reap the window.
    let _error = command.exec();
    ExitCode::FAILURE
}
