//! Run the screenshot window or CLI with writes confined to its private working directory.
#![forbid(unsafe_code)]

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
    let mut args = std::env::args_os().skip(1);
    let Some(program) = args.next() else {
        return ExitCode::FAILURE;
    };
    if confine_writes().is_none() {
        return ExitCode::FAILURE;
    }
    // Exec keeps the same PID, so the screenshot runner can reap the window.
    let _error = Command::new(program).args(args).exec();
    ExitCode::FAILURE
}
