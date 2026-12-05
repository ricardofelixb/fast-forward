//! Snapshot tests of what `ff` prints.

use std::process::Command;

use insta_cmd::assert_cmd_snapshot;

fn ff() -> Command {
    Command::new(env!("CARGO_BIN_EXE_ff"))
}

#[test]
fn version() {
    assert_cmd_snapshot!(ff().arg("--version"));
}

#[test]
fn help() {
    assert_cmd_snapshot!(ff().arg("--help"));
}
