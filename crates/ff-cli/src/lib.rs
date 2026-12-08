//! Shared entry point for the `fast-forward` command and its `ff` alias.
#![forbid(unsafe_code)]
#![warn(clippy::wildcard_enum_match_arm)]

mod cli;
#[cfg(feature = "ui")]
mod launcher;
mod output;
mod route;
mod skill;

use std::{
    env,
    ffi::OsString,
    path::PathBuf,
    process::{Command, ExitCode},
};

fn retry_generation_on_cpu(args: &[OsString], error: &anyhow::Error, json: bool) -> ExitCode {
    use anyhow::Context as _;

    // ort cannot switch cores in this process. CUDA setup fails before generation writes anything.
    output::generation_progress()(ff_generate::Progress::CpuFallback(error));
    let status = env::current_exe().and_then(|exe| {
        Command::new(exe)
            .args(args.iter().skip(1))
            .env("CUDA_VISIBLE_DEVICES", "-1")
            .status()
    });
    match status.context("restarting generation on CPU") {
        Ok(status) => status
            .code()
            .and_then(|code| u8::try_from(code).ok())
            .map_or(ExitCode::FAILURE, ExitCode::from),
        Err(error) => output::failure(&error, json),
    }
}

/// Run the command line with the current process arguments.
pub fn run() -> ExitCode {
    let args: Vec<_> = env::args_os().collect();
    match cli::build().try_get_matches_from(&args) {
        Ok(matches) => {
            let json = matches.get_flag("json");
            let project = matches.get_one::<PathBuf>("project").map(PathBuf::as_path);
            match cli::operation(&matches).and_then(|command| route::run(command, project, json)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) if ff_generate::needs_cpu_restart(&error) => {
                    retry_generation_on_cpu(&args, &error, json)
                }
                Err(error) => output::failure(&error, json),
            }
        }
        Err(error) => {
            let json = args
                .iter()
                .skip(1)
                .take_while(|arg| *arg != "--")
                .any(|arg| arg == "--json");
            output::clap(&error, json)
        }
    }
}
