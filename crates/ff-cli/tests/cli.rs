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

#[test]
fn measure_help() {
    assert_cmd_snapshot!(ff().args(["measure", "--help"]));
}

#[test]
fn track_help() {
    assert_cmd_snapshot!(ff().args(["track", "--help"]));
}

#[test]
fn clip_help() {
    assert_cmd_snapshot!(ff().args(["clip", "--help"]));
}

#[test]
fn audio_help() {
    assert_cmd_snapshot!(ff().args(["audio", "--help"]));
    assert_cmd_snapshot!(
        "audio_offset_help",
        ff().args(["audio", "offset", "--help"])
    );
    assert_cmd_snapshot!("audio_gain_help", ff().args(["audio", "gain", "--help"]));
}

#[test]
fn sample_set_help() {
    assert_cmd_snapshot!(ff().args(["sample", "set", "--help"]));
}

#[test]
fn audio_import_help() {
    assert_cmd_snapshot!(ff().args(["audio", "import", "--help"]));
}

#[test]
fn track_add_help() {
    assert_cmd_snapshot!(ff().args(["track", "add", "--help"]));
}
