use std::{collections::BTreeMap, path::PathBuf};

use anyhow::{Context, Result};
use clap::{Arg, ArgAction, ArgMatches, Command, value_parser};
use ff_core::{Argument, Command as Operation, CommandSpec, ParamSpec, ParamType, registry};
use serde_json::{Map, Value};

pub(crate) fn groups() -> BTreeMap<&'static str, Vec<&'static CommandSpec>> {
    let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for spec in registry() {
        groups.entry(spec.parts().0).or_default().push(spec);
    }
    groups
}

pub(crate) fn build() -> Command {
    let mut root = branch("ff")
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
        );
    for (group, specs) in groups() {
        if group.is_empty() {
            root = root.subcommands(specs.into_iter().map(|spec| leaf(spec.name, spec)));
        } else {
            root = root.subcommand(command_group(
                group,
                specs
                    .into_iter()
                    .map(|spec| (spec.parts().1, spec))
                    .collect(),
            ));
        }
    }
    root
}

fn branch(name: &'static str) -> Command {
    Command::new(name)
        .subcommand_required(true)
        .arg_required_else_help(true)
        .disable_help_subcommand(true)
}

fn command_group(
    name: &'static str,
    commands: Vec<(&'static str, &'static CommandSpec)>,
) -> Command {
    let mut group = branch(name).about(format!("{name} commands"));
    let mut examples = Vec::new();
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (path, spec) in commands {
        examples.push(spec.example);
        if let Some((group, rest)) = path.split_once(' ') {
            groups.entry(group).or_default().push((rest, spec));
        } else {
            group = group.subcommand(leaf(path, spec));
        }
    }
    group
        .after_help(format!("Examples:\n  {}", examples.join("\n  ")))
        .subcommands(
            groups
                .into_iter()
                .map(|(name, specs)| command_group(name, specs)),
        )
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
                | ParamType::InputChannel { .. }
                | ParamType::Pitch
                | ParamType::BlockValue
        ));
    if let Some(default) = param.default.filter(|_| param.argument != Argument::Switch) {
        arg = arg.default_value(default);
    }
    match param.argument {
        Argument::Flag(label) => arg.long(param.name).value_name(label),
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
        .try_get_matches_from(std::iter::once("ff").chain(words.iter().map(String::as_str)))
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
    crate::route::absolute_file(&mut command)?;
    Ok(command.into())
}

pub(crate) fn operation(matches: &ArgMatches) -> Result<Operation> {
    let (name, mut args) = matches
        .subcommand()
        .context("choose a command. Use --help.")?;
    let mut path = name.to_owned();
    while let Some((name, next)) = args.subcommand() {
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
            let value = if param.argument == Argument::Rest {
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
        ] {
            let Request::Command(command) = parse_line(line).unwrap() else {
                panic!("expected one command");
            };
            assert_eq!(command, Operation::parse_text(name, args).unwrap());
        }
        assert!(parse_line("state --project=song.ffp").is_err());
    }
}
