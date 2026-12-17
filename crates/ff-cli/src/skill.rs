use std::{collections::BTreeMap, fmt::Write};

use ff_core::{CommandError, CommandSpec, Kind, registry};
use ff_engine::query::command_catalog;
use serde_json::Value;

use crate::output::usage;

#[cfg(test)]
mod gate;
pub(crate) mod install;

pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");
const NAME: &str = "fast-forward";
const SOURCE: &str = include_str!("../skill/SKILL.md");
const COMMANDS_OUTLINE: &str = include_str!("../skill/references/commands.md");
const OUTLINE_PROSE_LIMIT: usize = 120;
// Keep names sorted; these are also the names in the JSON manifest and error hint.
const REFERENCES: &[(&str, &str)] = &[
    (
        "ableton-import",
        include_str!("../skill/references/ableton-import.md"),
    ),
    ("commands", COMMANDS_OUTLINE),
    (
        "controllers",
        include_str!("../skill/references/controllers.md"),
    ),
    (
        "generation",
        include_str!("../skill/references/generation.md"),
    ),
    (
        "listening",
        include_str!("../skill/references/listening.md"),
    ),
    (
        "mix-automation",
        include_str!("../skill/references/mix-automation.md"),
    ),
    ("mixing", include_str!("../skill/references/mixing.md")),
    ("scale", include_str!("../skill/references/scale.md")),
    ("session", include_str!("../skill/references/session.md")),
    (
        "sound-and-mix",
        include_str!("../skill/references/sound-and-mix.md"),
    ),
    ("stems", include_str!("../skill/references/stems.md")),
    (
        "targeted-edits",
        include_str!("../skill/references/targeted-edits.md"),
    ),
    ("workflow", include_str!("../skill/references/workflow.md")),
];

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
    if name == "commands" {
        render_commands(source)
    } else {
        Ok(source.to_owned())
    }
}

fn render_commands(outline: &str) -> Result<String, CommandError> {
    let catalog = command_catalog();
    let rows: BTreeMap<_, _> = catalog["commands"]
        .as_array()
        .expect("the command catalog has a commands array")
        .iter()
        .map(|row| (row["name"].as_str().expect("each command has a name"), row))
        .collect();
    let mut specs: BTreeMap<_, _> = registry()
        .iter()
        .map(|spec| (spec.name, Some(spec)))
        .collect();
    let mut prose_lines = 0;
    let mut text = String::new();
    for line in outline.lines() {
        let Some(name) = line.strip_prefix("@ ") else {
            prose_lines += 1;
            text.push_str(line);
            text.push('\n');
            continue;
        };
        let spec = specs
            .get_mut(name)
            .ok_or_else(|| {
                outline_error(format!("Unknown command {name:?} in the skill outline."))
            })?
            .take()
            .ok_or_else(|| {
                outline_error(format!("Duplicate command {name:?} in the skill outline."))
            })?;
        write_entry(&mut text, spec, rows[name]);
    }
    if let Some(spec) = specs.values().flatten().next() {
        return Err(outline_error(format!(
            "Missing command {:?} in the skill outline.",
            spec.name
        )));
    }
    if prose_lines > OUTLINE_PROSE_LIMIT {
        return Err(outline_error(format!(
            "The skill outline has {prose_lines} non-directive lines; the limit is {OUTLINE_PROSE_LIMIT}."
        )));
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

fn write_entry(text: &mut String, spec: &CommandSpec, row: &Value) {
    writeln!(
        text,
        "### {}\n\n{}\n\nUsage: `{}`\n",
        spec.name,
        spec.summary,
        usage(spec)
    )
    .expect("writing to a String cannot fail");
    for param in row["params"]
        .as_array()
        .expect("each command has a params array")
    {
        write_parameter(text, param);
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
    .expect("writing to a String cannot fail");
}

fn write_parameter(text: &mut String, param: &Value) {
    let fields: Vec<_> = ["type", "min", "max", "unit", "default", "values"]
        .into_iter()
        .filter_map(|key| {
            let value = &param[key];
            if value.is_null() || (key == "unit" && value == "") {
                return None;
            }
            Some(if let Some(raw) = value.as_str() {
                format!("{key}: `{raw}`")
            } else {
                format!("{key}: `{value}`")
            })
        })
        .collect();
    let name = param["name"].as_str().expect("each parameter has a name");
    let help = param["help"]
        .as_str()
        .expect("each parameter has help text");
    writeln!(text, "- `{name}`: {help} ({})", fields.join(", "))
        .expect("writing to a String cannot fail");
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
                format!("{COMMANDS_OUTLINE}@ clip splice\n"),
                "Unknown",
                "clip splice",
            ),
        ] {
            let error = render_commands(&outline)
                .map(drop)
                .expect_err("invalid command coverage");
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
        let error = render_commands(&oversized)
            .map(drop)
            .expect_err("121 non-directive lines");
        assert!(error.message().contains("120"), "{error}");
    }
}
