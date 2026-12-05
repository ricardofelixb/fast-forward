//! The `ff` command line for Fast Forward.
#![forbid(unsafe_code)]

mod output;
mod wav;

use std::{
    env, io,
    path::{Path, PathBuf},
    process::ExitCode,
    str::FromStr,
};

use anyhow::{Context, Result, bail};
use clap::{Arg, ArgAction, ArgMatches, Command, value_parser};
use ff_core::{Command as Edit, Document, FileError, Project};

fn cli() -> Command {
    Command::new("ff")
        .about("Fast Forward: the AI+Human DAW")
        .version(env!("CARGO_PKG_VERSION"))
        .arg_required_else_help(true)
        .arg(
            Arg::new("project")
                .short('p')
                .long("project")
                .global(true)
                .value_name("FILE")
                .value_parser(value_parser!(PathBuf))
                .help("Edit a project file"),
        )
        .arg(
            Arg::new("json")
                .long("json")
                .global(true)
                .action(ArgAction::SetTrue)
                .help("Print JSON instead of text"),
        )
        .subcommand(group(
            "project",
            "Create a project",
            Command::new("new").arg(path("file")),
        ))
        .subcommand(group(
            "track",
            "Edit tracks",
            Command::new("add").arg(Arg::new("name")),
        ))
        .subcommand(group(
            "note",
            "Edit notes",
            Command::new("add")
                .arg(required("track"))
                .arg(required("pitch").allow_negative_numbers(true))
                .arg(required("start").allow_negative_numbers(true))
                .arg(required("length").allow_negative_numbers(true))
                .arg(
                    Arg::new("vel")
                        .long("vel")
                        .value_name("N")
                        .default_value("100")
                        .allow_negative_numbers(true)
                        .help("MIDI velocity from 1 to 127"),
                ),
        ))
        .subcommand(group(
            "tempo",
            "Edit tempo",
            Command::new("set").arg(required("bpm").allow_negative_numbers(true)),
        ))
        .subcommand(Command::new("state").about("Show the project"))
        .subcommand(
            Command::new("render")
                .about("Render a stereo WAV")
                .arg(path("out.wav"))
                .arg(
                    Arg::new("tail")
                        .long("tail")
                        .value_name("SECONDS")
                        .value_parser(value_parser!(f64))
                        .allow_negative_numbers(true)
                        .help("Override the automatic release tail"),
                ),
        )
}

fn group(name: &'static str, help: &'static str, sub: Command) -> Command {
    Command::new(name)
        .about(help)
        .arg_required_else_help(true)
        .subcommand(sub)
}

fn required(name: &'static str) -> Arg {
    Arg::new(name).required(true)
}

fn path(name: &'static str) -> Arg {
    required(name).value_parser(value_parser!(PathBuf))
}

fn argument<T: Clone + Send + Sync + 'static>(args: &ArgMatches, name: &str) -> Result<T> {
    args.get_one::<T>(name)
        .cloned()
        .with_context(|| format!("missing {name}."))
}

fn parse<T: FromStr>(args: &ArgMatches, name: &str) -> Result<T>
where
    T::Err: std::fmt::Display,
{
    let text = argument::<String>(args, name)?;
    text.parse()
        .map_err(|error| anyhow::anyhow!("invalid {name} {text:?}: {error}"))
}

fn run(matches: &ArgMatches, json: bool) -> Result<()> {
    let (name, args) = matches
        .subcommand()
        .context("choose a command. Use --help.")?;
    if let ("project", Some(("new", args))) = (name, args.subcommand()) {
        return create(&argument::<PathBuf>(args, "file")?, json);
    }

    let file = matches
        .get_one::<PathBuf>("project")
        .context("no project. Pass -p FILE.")?;
    let project =
        Project::load(file).with_context(|| format!("could not load {}", file.display()))?;
    let mut document = Document::new(project);
    match name {
        "state" => output::state(&document, json),
        "render" => render(file, document.project(), args, json),
        _ => {
            let outcome = document.execute(edit(name, args)?)?;
            document
                .project()
                .save(file)
                .with_context(|| format!("could not save {}", file.display()))?;
            output::edited(&outcome, json)
        }
    }
}

fn create(file: &Path, json: bool) -> Result<()> {
    let stem = file
        .file_stem()
        .context("pass a project filename.")?
        .to_string_lossy();
    match Project::new(stem).save_new(file) {
        Err(FileError::Io(error)) if error.kind() == io::ErrorKind::AlreadyExists => {
            bail!("project already exists: {}.", file.display());
        }
        result => result.with_context(|| format!("could not create {}", file.display()))?,
    }
    output::created(file, json)
}

fn render(file: &Path, project: &Project, args: &ArgMatches, json: bool) -> Result<()> {
    let out = argument::<PathBuf>(args, "out.wav")?;
    let tail = args.get_one::<f64>("tail").copied();
    if tail.is_some_and(|s| !s.is_finite() || s < 0.0) {
        bail!("tail must be a finite, nonnegative number of seconds.");
    }
    if out
        .canonicalize()
        .is_ok_and(|dest| file.canonicalize().is_ok_and(|source| dest == source))
    {
        bail!("the WAV path must not be the project file.");
    }
    let (duration, peak) = wav::render(project, &out, tail)
        .with_context(|| format!("could not render {}", out.display()))?;
    output::rendered(&out, duration, peak, json)
}

fn edit(name: &str, args: &ArgMatches) -> Result<Edit> {
    let cmd = match (name, args.subcommand()) {
        ("track", Some(("add", sub))) => Edit::TrackAdd {
            name: sub.get_one::<String>("name").cloned(),
        },
        ("note", Some(("add", sub))) => Edit::NoteAdd {
            track: argument(sub, "track")?,
            pitch: parse(sub, "pitch")?,
            start: parse(sub, "start")?,
            length: parse(sub, "length")?,
            vel: parse(sub, "vel")?,
        },
        ("tempo", Some(("set", sub))) => Edit::TempoSet {
            bpm: parse(sub, "bpm")?,
        },
        _ => bail!("unknown command. Use --help."),
    };
    Ok(cmd)
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().collect();
    match cli().try_get_matches_from(&args) {
        Ok(matches) => {
            let json = matches.get_flag("json");
            match run(&matches, json) {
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
    }
}
