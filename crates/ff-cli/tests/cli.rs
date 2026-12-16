//! Snapshot tests of what `fast-forward` prints.

use std::process::Command;

use insta_cmd::assert_cmd_snapshot;

fn fast_forward() -> Command {
    Command::new(env!("CARGO_BIN_EXE_fast-forward"))
}

#[test]
fn version() {
    assert_cmd_snapshot!(fast_forward().arg("--version"));
}

#[test]
fn help() {
    assert_cmd_snapshot!(fast_forward().arg("--help"));
}

#[test]
fn measure_help() {
    assert_cmd_snapshot!(fast_forward().args(["measure", "--help"]));
}

#[test]
fn listen_help() {
    assert_cmd_snapshot!(fast_forward().args(["listen", "--help"]));
}

#[test]
fn track_help() {
    assert_cmd_snapshot!(fast_forward().args(["track", "--help"]));
}

#[test]
fn clip_help() {
    assert_cmd_snapshot!(fast_forward().args(["clip", "--help"]));
}

#[test]
fn audio_help() {
    assert_cmd_snapshot!(fast_forward().args(["audio", "--help"]));
    assert_cmd_snapshot!(
        "audio_offset_help",
        fast_forward().args(["audio", "offset", "--help"])
    );
    assert_cmd_snapshot!(
        "audio_gain_help",
        fast_forward().args(["audio", "gain", "--help"])
    );
}

#[test]
fn scale_help() {
    assert_cmd_snapshot!(fast_forward().args(["scale", "--help"]));
    assert_cmd_snapshot!(
        "scale_match_help",
        fast_forward().args(["scale", "match", "--help"])
    );
}

#[test]
fn sample_set_help() {
    assert_cmd_snapshot!(fast_forward().args(["sample", "set", "--help"]));
}

#[test]
fn audio_import_help() {
    assert_cmd_snapshot!(fast_forward().args(["audio", "import", "--help"]));
}

#[test]
fn track_add_help() {
    assert_cmd_snapshot!(fast_forward().args(["track", "add", "--help"]));
}
