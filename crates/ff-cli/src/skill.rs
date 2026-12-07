use std::{
    collections::BTreeMap,
    fmt::{self, Write},
};

use ff_core::{CommandError, CommandSpec, Kind, registry};
use ff_engine::query::command_catalog;
use serde_json::Value;

use crate::output::usage;

pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");
const SOURCE: &str = include_str!("../skill/SKILL.md");
const COMMANDS_OUTLINE: &str = include_str!("../skill/references/commands.md");
// Keep names sorted; these are also the names in the JSON manifest and error hint.
const REFERENCES: &[(&str, &str)] = &[("commands", COMMANDS_OUTLINE)];

pub(crate) fn text() -> String {
    SOURCE.replace("{{version}}", VERSION)
}

pub(crate) fn reference_names() -> impl Iterator<Item = &'static str> {
    REFERENCES.iter().map(|&(name, _)| name)
}

pub(crate) fn reference(name: &str) -> Result<String, CommandError> {
    let source = REFERENCES
        .iter()
        .find_map(|&(key, source)| (key == name).then_some(source))
        .ok_or_else(|| {
            let hint = format!(
                "Available references: {}.",
                reference_names().collect::<Vec<_>>().join(", ")
            );
            CommandError::new(
                "unknown_reference",
                format!("Unknown skill reference {name:?}. {hint}"),
                hint,
            )
        })?;
    render_commands(source)
}

fn render_commands(outline: &str) -> Result<String, CommandError> {
    let catalog = command_catalog();
    let rows: BTreeMap<_, _> = catalog["commands"]
        .as_array()
        .expect("the command catalog has a commands array")
        .iter()
        .map(|row| (row["name"].as_str().expect("each command has a name"), row))
        .collect();
    let mut text = String::new();
    for line in outline.lines() {
        if let Some(name) = line.strip_prefix("@ ") {
            let spec = registry()
                .iter()
                .find(|spec| spec.name == name)
                .ok_or_else(|| {
                    outline_error(format!("Unknown command {name:?} in the skill outline."))
                })?;
            write_entry(&mut text, spec, rows[name]).expect("writing to a String cannot fail");
        } else {
            text.push_str(line);
            text.push('\n');
        }
    }
    Ok(text)
}

fn outline_error(message: String) -> CommandError {
    CommandError::new(
        "invalid_skill_outline",
        message,
        "Check the bundled commands.md against the command registry.",
    )
}

fn write_entry(text: &mut String, spec: &CommandSpec, row: &Value) -> fmt::Result {
    writeln!(
        text,
        "### {}\n\n{}\n\nUsage: `{}`\n",
        spec.name,
        spec.summary,
        usage(spec)
    )?;
    for param in row["params"]
        .as_array()
        .expect("each command has a params array")
    {
        write_parameter(text, param)?;
    }
    if !spec.params.is_empty() {
        text.push('\n');
    }
    let yes_no = |value| if value { "yes" } else { "no" };
    writeln!(
        text,
        "Undoable: {}\n\nLive session required: {}\n\nExample: `{}`\n",
        yes_no(spec.kind == Kind::Edit),
        yes_no(spec.needs_app()),
        spec.example
    )
}

fn write_parameter(text: &mut String, param: &Value) -> fmt::Result {
    let fields: Vec<_> = ["type", "min", "max", "unit", "default", "values"]
        .into_iter()
        .filter_map(|key| match &param[key] {
            Value::Null => None,
            Value::String(value) => Some(format!("{key}: `{value}`")),
            value => Some(format!("{key}: `{value}`")),
        })
        .collect();
    let name = param["name"].as_str().expect("each parameter has a name");
    let help = param["help"]
        .as_str()
        .expect("each parameter has help text");
    writeln!(text, "- `{name}`: {help} ({})", fields.join(", "))
}

#[cfg(test)]
mod tests {
    use super::{COMMANDS_OUTLINE, render_commands};

    #[test]
    fn skill_commands_rejects_missing_duplicate_and_unknown_directives() {
        for (outline, reason, name) in [
            (
                COMMANDS_OUTLINE.replace("@ track add\n", ""),
                "Missing",
                "track add",
            ),
            (
                format!("{COMMANDS_OUTLINE}@ track add\n"),
                "Duplicate",
                "track add",
            ),
            (
                format!("{COMMANDS_OUTLINE}@ clip split\n"),
                "Unknown",
                "clip split",
            ),
        ] {
            let error = render_commands(&outline).expect_err("invalid command coverage");
            assert!(error.message().contains(reason), "{error}");
            assert!(error.message().contains(name), "{error}");
        }
    }

    #[test]
    fn skill_commands_line_limit_exempts_only_valid_directives() {
        let directives = COMMANDS_OUTLINE
            .lines()
            .filter(|line| line.starts_with("@ "))
            .collect::<Vec<_>>()
            .join("\n");
        let at_limit = format!("{directives}\n{}", "\n".repeat(120));
        assert!(render_commands(&at_limit).is_ok());

        let oversized = format!("{at_limit}@not-a-directive\n");
        let error = render_commands(&oversized).expect_err("121 non-directive lines");
        assert!(error.message().contains("120"), "{error}");
    }
}
