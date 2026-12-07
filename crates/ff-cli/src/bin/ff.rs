//! Compatibility entry point for existing `ff` scripts.
#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    ff_cli::run()
}
