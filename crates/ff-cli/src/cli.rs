use std::{collections::BTreeMap, path::PathBuf};

use anyhow::{Context, Result};
use clap::{Arg, ArgAction, ArgMatches, Command, parser::ValueSource, value_parser};
use ff_core::{Argument, Command as Operation, CommandSpec, ParamSpec, ParamType, registry};
use serde_json::{Map, Value};

pub(crate) const NAME: &str = "fast-forward";

pub(crate) fn groups() -> BTreeMap<&'static str, Vec<&'static CommandSpec>> {
    let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for spec in registry() {
        groups.entry(spec.parts().0).or_default().push(spec);
    }
    groups
}

pub(crate) fn build() -> Command {
    branch(NAME)
        .bin_name(NAME)
        .about("Fast Forward: the AI+Human DAW")
        .version(env!("CARGO_PKG_VERSION"))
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
        .subcommands(subcommands(registry().iter().map(|spec| (spec.name, spec))))
}

fn branch(name: &'static str) -> Command {
    Command::new(name)
        .subcommand_required(true)
        .arg_required_else_help(true)
        .disable_help_subcommand(true)
}

fn subcommands(
    specs: impl IntoIterator<Item = (&'static str, &'static CommandSpec)>,
) -> Vec<Command> {
    let mut leaves = Vec::new();
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (path, spec) in specs {
        if let Some((group, rest)) = path.split_once(' ') {
            groups.entry(group).or_default().push((rest, spec));
        } else {
            leaves.push((path, spec));
        }
    }
    let mut parents = BTreeMap::new();
    let mut commands = Vec::new();
    for (name, spec) in leaves {
        if groups.contains_key(name) {
            parents.insert(name, spec);
        } else {
            commands.push(leaf(name, spec));
        }
    }
    commands.extend(
        groups
            .into_iter()
            .map(|(name, children)| command_group(name, parents.get(name).copied(), children)),
    );
    commands
}

fn command_group(
    name: &'static str,
    spec: Option<&CommandSpec>,
    children: Vec<(&'static str, &'static CommandSpec)>,
) -> Command {
    let group = if let Some(spec) = spec {
        leaf(name, spec)
            .disable_help_subcommand(true)
            .subcommand_negates_reqs(true)
    } else {
        let examples: Vec<_> = children.iter().map(|(_, spec)| spec.example).collect();
        branch(name)
            .about(format!("{name} commands"))
            .after_help(format!("Examples:\n  {}", examples.join("\n  ")))
    };
    group.subcommands(subcommands(children))
}

fn leaf(name: &'static str, spec: &CommandSpec) -> Command {
    Command::new(name)
        .about(spec.summary)
        .after_help(format!("Example: {}", spec.example))
        .args(spec.params.iter().map(arg))
}

fn arg(param: &ParamSpec) -> Arg {
    let mut arg = Arg::new(param.name)
        .required(param.required)
        .help(param.help)
        .allow_negative_numbers(matches!(
            param.ty,
            ParamType::Beats
                | ParamType::SongBeat
                | ParamType::AutomationValue
                | ParamType::Float { .. }
                | ParamType::Integer { .. }
                | ParamType::Seed
                | ParamType::InputChannel { .. }
                | ParamType::Pitch
                | ParamType::BlockValue
                | ParamType::ClapValue
        ));
    if let Some(default) = param.default.filter(|_| param.argument != Argument::Switch) {
        arg = arg.default_value(default);
    }
    match param.argument {
        Argument::Flag(label) => arg.long(param.name).value_name(label),
        Argument::RepeatFlag(label) => arg
            .long(param.name)
            .value_name(label)
            .action(ArgAction::Append),
        Argument::Switch => arg.long(param.name).action(ArgAction::SetTrue),
        Argument::Rest => arg.num_args(1..),
        Argument::Positional => arg.value_name(value_label(param)),
    }
}

pub(crate) fn value_label(param: &ParamSpec) -> &'static str {
    if matches!(param.ty, ParamType::OnOff) {
        "on|off"
    } else if matches!(param.ty, ParamType::InputChannel { .. }) {
        "channel|off"
    } else {
        param.name
    }
}

#[cfg(feature = "ui")]
pub(crate) fn parse_line(line: &str) -> Result<ff_engine::Request> {
    let words = shlex::split(line).context("unclosed quote or escape in command")?;
    let matches = build()
        .try_get_matches_from(std::iter::once(NAME).chain(words.iter().map(String::as_str)))
        .map_err(|error| {
            anyhow::anyhow!(
                "{}",
                error
                    .to_string()
                    .lines()
                    .find(|line| !line.is_empty())
                    .unwrap_or("invalid command")
            )
        })?;
    if matches.get_one::<PathBuf>("project").is_some() {
        anyhow::bail!("-p is not available in the window prompt");
    }
    let mut command = operation(&matches)?;
    if matches!(
        command,
        Operation::Generate { .. }
            | Operation::GenerateModels
            | Operation::GenerateModelsDir { .. }
            | Operation::ImportAbleton { .. }
            | Operation::ControllerSetup { .. }
            | Operation::ControllerStatus
    ) {
        anyhow::bail!("{} is available only in the terminal", command.spec().name);
    }
    crate::route::absolute_file(&mut command)?;
    Ok(command.into())
}

pub(crate) fn operation(matches: &ArgMatches) -> Result<Operation> {
    let (name, mut args) = matches
        .subcommand()
        .context("choose a command. Use --help.")?;
    let mut path = name.to_owned();
    while let Some((name, next)) = args.subcommand() {
        if let Some(parent) = registry().iter().find(|spec| spec.name == path)
            && parent
                .params
                .iter()
                .any(|param| args.value_source(param.name) == Some(ValueSource::CommandLine))
        {
            anyhow::bail!("arguments for {path} are not valid with {path} {name}");
        }
        path.push(' ');
        path.push_str(name);
        args = next;
    }
    let spec = registry()
        .iter()
        .find(|spec| spec.name == path)
        .expect("the CLI tree was generated from the registry");
    let mut values = Map::new();
    for param in spec.params {
        if param.argument == Argument::Switch {
            values.insert(param.name.into(), Value::Bool(args.get_flag(param.name)));
        } else if let Some(mut items) = args.get_many::<String>(param.name) {
            let value = if param.argument.is_list() {
                items.cloned().map(Value::from).collect()
            } else {
                Value::from(
                    items
                        .next()
                        .expect("a scalar argument has one value")
                        .as_str(),
                )
            };
            values.insert(param.name.to_owned(), value);
        }
    }
    Ok(spec.parse_args(values)?)
}

#[cfg(all(test, feature = "ui"))]
mod tests {
    use super::{Operation, parse_line};
    use ff_engine::Request;

    #[test]
    fn prompt_resolves_audio_scale_input_from_the_callers_directory() {
        let Request::Command(command) = parse_line("audio scale 'loops/my take.wav'").unwrap()
        else {
            panic!("expected one command");
        };
        let absolute = std::path::absolute("loops/my take.wav").unwrap();
        assert_eq!(
            command,
            Operation::parse_text("audio scale", &[absolute.to_str().unwrap()]).unwrap()
        );
    }

    #[test]
    fn prompt_accepts_shell_quoting_and_registry_flags() {
        for (line, name, args) in [
            (
                "track rename t1 'lead synth'",
                "track rename",
                &["t1", "lead synth"][..],
            ),
            (
                "note add t1 C4 0 1 --vel 90",
                "note add",
                &["t1", "C4", "0", "1", "--vel", "90"][..],
            ),
            (
                "return effect add r1 delay --id echo",
                "return effect add",
                &["r1", "delay", "--id", "echo"][..],
            ),
            ("skill", "skill", &[][..]),
            (
                "skill --reference commands",
                "skill",
                &["--reference", "commands"][..],
            ),
            ("skill install", "skill install", &[][..]),
        ] {
            let Request::Command(command) = parse_line(line).unwrap() else {
                panic!("expected one command");
            };
            assert_eq!(command, Operation::parse_text(name, args).unwrap());
        }
        assert!(parse_line("state --project=song.ffp").is_err());
    }
}
