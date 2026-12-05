//! The `ff` command line for Fast Forward.
#![forbid(unsafe_code)]

use std::process::ExitCode;

use clap::Command;

/// Builds the command line definition.
fn cli() -> Command {
    Command::new("ff")
        .about("Fast Forward: the AI+Human DAW")
        .version(env!("CARGO_PKG_VERSION"))
}

fn main() -> ExitCode {
    let _matches = cli().get_matches();
    ExitCode::SUCCESS
}
