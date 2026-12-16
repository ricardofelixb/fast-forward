//! Shared entry point for the `fast-forward` command and its `ff` alias.
#![forbid(unsafe_code)]
#![warn(clippy::wildcard_enum_match_arm)]

mod cli;
mod controller;
#[cfg(feature = "ui")]
mod launcher;
mod output;
mod route;
mod skill;

use std::{env, path::PathBuf, process::ExitCode};

/// Run the command line with the current process arguments.
pub fn run() -> ExitCode {
    let args: Vec<_> = env::args_os().collect();
    if args.len() == 2 && args[1] == route::listen::WORKER {
        return if route::listen::worker().is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let result = match cli::build().try_get_matches_from(&args) {
        Ok(matches) => {
            let json = matches.get_flag("json");
            let project = matches.get_one::<PathBuf>("project").map(PathBuf::as_path);
            match cli::operation(&matches).and_then(|command| route::run(command, project, json)) {
                Ok(()) => ExitCode::SUCCESS,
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
    };
    ff_clap::shutdown();
    result
}
