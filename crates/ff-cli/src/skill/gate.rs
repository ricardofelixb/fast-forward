use std::collections::BTreeSet;

use anyhow::{Context, Result, ensure};
use ff_core::Command;

use super::{NAME, REFERENCES, SOURCE};
use crate::cli;

#[derive(Debug, PartialEq, Eq)]
enum Example {
    Cli(String),
    Wire(String),
}

fn examples(text: &str) -> Vec<(usize, Example)> {
    let mut found = Vec::new();
    let mut shell = ShellExample::default();
    for (number, language, raw) in markdown_parts(text) {
        let line = raw.trim_start();
        let example_line = !line.is_empty() && !line.starts_with('#');
        match language {
            Some("sh") if example_line => {
                shell.push_line(number, raw.trim_end_matches(['\r', '\n']));
                if !shell.text.ends_with('\\') {
                    shell.finish(&mut found);
                }
            }
            Some("jsonl") if example_line => {
                found.push((number, Example::Wire(line.trim_end().to_owned())));
            }
            Some("") => shell.finish(&mut found),
            Some(_) => {}
            None => {
                for (number, prose, code) in inline_parts(number, raw) {
                    let Some(code) = code else { continue };
                    let command = code.replace("\r\n", " ").replace('\n', " ");
                    let command = command.trim();
                    if command.starts_with("ff ") {
                        let start = number + line_breaks(prose);
                        found.push((start, Example::Cli(command.to_owned())));
                    }
                }
            }
        }
    }
    shell.finish(&mut found);
    found
}

// Group prose lines so inline spans can wrap, but keep fence contents line by line.
// None is prose; an empty language marks the fence itself or an unlabelled block.
fn markdown_parts(text: &str) -> impl Iterator<Item = (usize, Option<&str>, &str)> {
    let mut lines = text.split_inclusive('\n').enumerate().peekable();
    let mut remaining = text;
    let mut fence: Option<(&str, &str)> = None;
    std::iter::from_fn(move || {
        let (index, raw) = lines.next()?;
        let marker = fence_marker(raw.trim_start());
        let language = match (fence, marker) {
            (Some((open, _)), Some((close, ""))) if close.starts_with(open) => {
                fence = None;
                Some("")
            }
            (Some((_, info)), _) => Some(info),
            (None, Some((open, info))) => {
                fence = Some((open, info));
                Some("")
            }
            (None, None) => None,
        };
        let mut length = raw.len();
        if language.is_none() && !raw.trim().is_empty() {
            while let Some((_, next)) = lines.next_if(|(_, line)| {
                let line = line.trim_start();
                !line.is_empty() && fence_marker(line).is_none()
            }) {
                length += next.len();
            }
        }
        let (part, rest) = remaining.split_at(length);
        remaining = rest;
        Some((index + 1, language, part))
    })
}

fn fence_marker(line: &str) -> Option<(&str, &str)> {
    let marker = *line.as_bytes().first()?;
    if !matches!(marker, b'`' | b'~') {
        return None;
    }
    let length = line.bytes().take_while(|&byte| byte == marker).count();
    let (run, info) = line.split_at(length);
    (length >= 3).then_some((run, info.trim()))
}

fn inline_parts(
    mut number: usize,
    mut text: &str,
) -> impl Iterator<Item = (usize, &str, Option<&str>)> {
    std::iter::from_fn(move || {
        let mut scan = text;
        while let Some((_, open, body)) = backticks(scan) {
            let mut rest = body;
            while let Some((prefix, close, after)) = backticks(rest) {
                if open == close {
                    let prose = text.split_at(text.len() - body.len() - open.len()).0;
                    let code = body.split_at(body.len() - rest.len() + prefix.len()).0;
                    let start = number;
                    number += line_breaks(prose) + line_breaks(code);
                    text = after;
                    return Some((start, prose, Some(code)));
                }
                rest = after;
            }
            scan = body;
        }
        (!text.is_empty()).then(|| (number, std::mem::take(&mut text), None))
    })
}

fn line_breaks(text: &str) -> usize {
    text.matches('\n').count()
}

fn backticks(text: &str) -> Option<(&str, &str, &str)> {
    let (prefix, rest) = text.split_at(text.find('`')?);
    let length = rest.bytes().take_while(|&byte| byte == b'`').count();
    let (run, after) = rest.split_at(length);
    Some((prefix, run, after))
}

#[derive(Default)]
struct ShellExample {
    text: String,
    line_starts: Vec<(usize, usize)>,
}

impl ShellExample {
    fn push_line(&mut self, number: usize, line: &str) {
        // Keep a pending backslash until there's another line to join to.
        self.text.pop();
        self.line_starts.push((self.text.len(), number));
        self.text.push_str(line);
    }

    fn finish(&mut self, found: &mut Vec<(usize, Example)>) {
        for (start, command) in shell_commands(&self.text) {
            let &(_, number) = self
                .line_starts
                .iter()
                .rfind(|&&(offset, _)| offset <= start)
                .expect("each shell command starts on an appended line");
            found.push((number, Example::Cli(command.to_owned())));
        }
        self.text.clear();
        self.line_starts.clear();
    }
}

fn shell_commands(line: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut start = 0;
    let mut redirect = None;
    let mut parts = Vec::new();
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        if std::mem::take(&mut escaped) {
            continue;
        }
        match ch {
            '\\' if quote != Some('\'') => escaped = true,
            '\'' | '"' if quote == Some(ch) => quote = None,
            '\'' | '"' if quote.is_none() => quote = Some(ch),
            _ if quote.is_some() || index < start => {}
            '<' | '>' => redirect = Some(index),
            '|' | ';' | '&' => {
                let rest = line.split_at(index).1;
                let width = match ch {
                    '|' if rest.starts_with("||") => 2,
                    '&' if rest.starts_with("&&") => 2,
                    '&' => continue,
                    _ => 1,
                };
                parts.push(shell_segment(line, start, index, redirect.take()));
                start = index + width;
            }
            _ => {}
        }
    }
    parts.push(shell_segment(line, start, line.len(), redirect));
    parts
        .into_iter()
        .filter(|(_, part)| shlex::Shlex::new(part).next().as_deref() == Some("ff"))
}

fn shell_segment(line: &str, start: usize, end: usize, redirect: Option<usize>) -> (usize, &str) {
    let end = redirect
        .filter(|&index| {
            let target = line.split_at(end).0.split_at(index + 1).1;
            shlex::split(target).is_some_and(|words| words.len() == 1)
        })
        .unwrap_or(end);
    let part = line.split_at(end).0.split_at(start).1;
    let trimmed = part.trim_start();
    (start + (part.len() - trimmed.len()), trimmed.trim_end())
}

fn check_commands(file: &str, text: &str) -> Result<()> {
    for (line, example) in examples(text) {
        let (source, result) = match &example {
            Example::Cli(source) => (source, check_cli(source)),
            Example::Wire(source) => (source, check_wire(source)),
        };
        result.with_context(|| format!("{file}:{line}: {source}"))?;
    }
    Ok(())
}

fn check_cli(source: &str) -> Result<()> {
    let words = shlex::split(source).context("unclosed quote or escape in command")?;
    let matches = cli::build().try_get_matches_from(&words)?;
    cli::operation(&matches)?.validate()?;
    for word in words.iter().skip(1) {
        let value = word
            .split_once('=')
            .map_or(word.as_str(), |(_, value)| value);
        ensure!(
            !value.starts_with('<') || !value.ends_with('>'),
            "use a real value instead of the placeholder {value:?}"
        );
    }
    Ok(())
}

fn check_wire(source: &str) -> Result<()> {
    Command::parse_wire(serde_json::from_str(source)?)?;
    Ok(())
}

fn check_shape(skill: &str, references: &[(&str, &str)]) -> Result<()> {
    check_line_budget("SKILL.md", skill, 100)?;
    check_front_matter(skill)?;
    let bundled: BTreeSet<_> = references.iter().map(|&(name, _)| name).collect();
    let linked = check_links("SKILL.md", skill, &bundled)?;
    for &(name, source) in references {
        let file = format!("references/{name}.md");
        ensure!(linked.contains(name), "{file} is not linked from SKILL.md");
        check_line_budget(&file, source, 200)?;
        check_links(&file, source, &bundled)?;
    }
    Ok(())
}

fn check_line_budget(file: &str, text: &str, limit: usize) -> Result<()> {
    let lines = text.lines().count();
    ensure!(
        lines <= limit,
        "{file} has {lines} lines; the limit is {limit}"
    );
    Ok(())
}

fn check_front_matter(skill: &str) -> Result<()> {
    let mut lines = skill.lines();
    ensure!(
        lines.next() == Some("---"),
        "SKILL.md: missing front matter"
    );
    let mut remaining = BTreeSet::from(["name", "description", "metadata"]);
    for line in lines {
        if line == "---" {
            ensure!(
                remaining.is_empty(),
                "SKILL.md: missing front matter key(s): {remaining:?}"
            );
            return Ok(());
        }
        // Only top-level keys are restricted. Metadata may contain nested fields.
        if line.trim().is_empty() || line.starts_with(|ch: char| ch.is_whitespace() || ch == '#') {
            continue;
        }
        let (key, value) = line
            .split_once(':')
            .context("SKILL.md: expected a front matter key")?;
        let key = key.trim_end();
        ensure!(
            remaining.remove(key),
            "SKILL.md: unexpected front matter key {key:?}"
        );
        if key == "name" {
            let value = value.trim();
            let name = value
                .strip_prefix('\'')
                .and_then(|value| value.strip_suffix('\''))
                .or_else(|| {
                    value
                        .strip_prefix('"')
                        .and_then(|value| value.strip_suffix('"'))
                })
                .unwrap_or(value);
            ensure!(
                name == NAME,
                "SKILL.md: front matter name must be {NAME}, got {name:?}"
            );
        }
    }
    anyhow::bail!("SKILL.md: unterminated front matter")
}

fn check_links<'a>(
    file: &str,
    text: &'a str,
    bundled: &BTreeSet<&str>,
) -> Result<BTreeSet<&'a str>> {
    let mut linked = BTreeSet::new();
    for (number, language, text) in markdown_parts(text) {
        if language.is_some() {
            continue;
        }
        let mut open_brackets = 0;
        for (number, prose, _) in inline_parts(number, text) {
            for (offset, line) in prose.lines().enumerate() {
                for name in reference_links(line, &mut open_brackets) {
                    let number = number + offset;
                    ensure!(
                        bundled.contains(name),
                        "{file}:{number}: references/{name}.md is not bundled"
                    );
                    linked.insert(name);
                }
            }
        }
    }
    Ok(linked)
}

fn reference_links<'a>(line: &'a str, open_brackets: &mut usize) -> impl Iterator<Item = &'a str> {
    let mut escaped = false;
    line.char_indices().filter_map(move |(index, ch)| {
        if std::mem::take(&mut escaped) {
            return None;
        }
        match ch {
            '\\' => escaped = true,
            '[' => *open_brackets += 1,
            ']' if *open_brackets > 0 => {
                *open_brackets -= 1;
                return reference_target(line.split_at(index).1.strip_prefix("](")?);
            }
            _ => {}
        }
        None
    })
}

fn reference_target(target: &str) -> Option<&str> {
    let (destination, _) = target.split_once(')')?;
    destination
        .split_whitespace()
        .next()?
        .trim_matches(['<', '>'])
        .strip_prefix("references/")?
        .split('#')
        .next()?
        .strip_suffix(".md")
}

#[test]
fn skill_gate_extracts_commands_and_batch_input() {
    let text = r#"Read `ff status --json`, then `ff track list`. Ignore `dirty`.
```sh
# ff clip split c1 4
ff -p 'my song.ffp' track rename t1 'lead synth | rhythm' \
    --json > 'new name.json' && diff old.json new.json || ff state --json
ff -p song.ffp batch < edits.jsonl | ff clip list --json; mv a b
fantasi generate whatever | ff track list
```
```text
`ff clip split c1 4`
```
```json
{"example":"`ff clip split c1 4`"}
```
```jsonl
# make the edit

{"cmd":"track rename","args":{"track":"t1","name":"lead synth"}}
```
"#;
    let cli = |text: &str| Example::Cli(text.to_owned());
    assert_eq!(
        examples(text),
        [
            (1, cli("ff status --json")),
            (1, cli("ff track list")),
            (
                4,
                cli("ff -p 'my song.ffp' track rename t1 'lead synth | rhythm'     --json")
            ),
            (5, cli("ff state --json")),
            (6, cli("ff -p song.ffp batch")),
            (6, cli("ff clip list --json")),
            (7, cli("ff track list")),
            (
                18,
                Example::Wire(
                    r#"{"cmd":"track rename","args":{"track":"t1","name":"lead synth"}}"#
                        .to_owned()
                )
            ),
        ]
    );
    check_commands("fixture.md", text).unwrap();
}

#[test]
fn skill_gate_reports_command_errors_at_the_source_line() {
    for (text, line, detail) in [
        ("Prose\n`ff clip split c1 4`", 2, "unrecognized subcommand"),
        ("```sh\nff state --bogus\n```", 2, "unexpected argument"),
        (
            "```sh\nff track list && \\\n# report state\n  ff state --bogus\n```",
            4,
            "unexpected argument",
        ),
        ("```sh\nff track volume \\\n  t1 999\n```", 2, "999"),
        ("`ff track mute <track>`", 1, "<track>"),
        ("`ff render <output>`", 1, "placeholder"),
        ("`ff track`", 1, "Usage: ff track"),
        (
            "```jsonl\n# batch\n\n{\"cmd\":\"clip split\",\"args\":{}}\n```",
            4,
            "clip split",
        ),
    ] {
        let error = check_commands("fixture.md", text).unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains(&format!("fixture.md:{line}:")),
            "{message}"
        );
        assert!(message.contains(detail), "{message}");
    }
}

#[test]
fn skill_gate_checks_wrapped_inline_commands() {
    let text = "Read `ff track\nlist`, then\n`ff clip\nsplit c1 4`.";
    let error = check_commands("fixture.md", text).unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.contains("fixture.md:3: ff clip split c1 4"),
        "{message}"
    );
    assert!(message.contains("unrecognized subcommand"), "{message}");
    assert_eq!(
        examples("Read `ff track\r\nlist`."),
        [(1, Example::Cli("ff track list".to_owned()))]
    );
}

#[test]
fn skill_gate_checks_bundled_commands() {
    check_commands("SKILL.md", SOURCE).unwrap();
    for &(name, source) in REFERENCES {
        check_commands(&format!("references/{name}.md"), source).unwrap();
    }
}

const LINKED_SKILL: &str = "---\nname: fast-forward\ndescription: Make a song.\nmetadata:\n  version: 1\n---\n[Guide](references/guide.md)\n";

#[test]
fn skill_gate_checks_bundled_shape() {
    check_shape(SOURCE, REFERENCES).unwrap();
}

#[test]
fn skill_gate_checks_source_line_budgets() {
    let skill = format!(
        "{LINKED_SKILL}{}",
        "\n".repeat(100 - LINKED_SKILL.lines().count())
    );
    let reference = "Guidance\n".repeat(200);
    check_shape(&skill, &[("guide", &reference)]).unwrap();
    let skill_error = check_shape(&format!("{skill}\n"), &[("guide", &reference)]).unwrap_err();
    assert!(skill_error.to_string().contains("SKILL.md has 101 lines"));
    let reference_error =
        check_shape(LINKED_SKILL, &[("guide", &format!("{reference}\n"))]).unwrap_err();
    assert!(
        reference_error
            .to_string()
            .contains("references/guide.md has 201 lines")
    );
}

#[test]
fn skill_gate_checks_reference_links() {
    let unlinked = check_shape(LINKED_SKILL, &[("guide", ""), ("extra", "")]).unwrap_err();
    assert!(
        unlinked
            .to_string()
            .contains("references/extra.md is not linked from SKILL.md")
    );
    let missing = check_shape(LINKED_SKILL, &[]).unwrap_err();
    assert!(
        missing
            .to_string()
            .contains("SKILL.md:7: references/guide.md is not bundled")
    );
    let nested = check_shape(
        LINKED_SKILL,
        &[(
            "guide",
            "Read the [missing guide](references/extra.md#details).",
        )],
    )
    .unwrap_err();
    assert!(
        nested
            .to_string()
            .contains("references/guide.md:1: references/extra.md is not bundled")
    );
}

#[test]
fn skill_gate_requires_matching_unescaped_link_brackets() {
    for not_a_link in [
        "Guide](references/guide.md)",
        r"\[Guide](references/guide.md)",
        r"[Guide\](references/guide.md)",
        "[Note] Guide](references/guide.md)",
    ] {
        let skill = LINKED_SKILL.replace("[Guide](references/guide.md)", not_a_link);
        let error = check_shape(&skill, &[("guide", "")]).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("references/guide.md is not linked")
        );
    }
    let skill = LINKED_SKILL.replace("[Guide]", "[Guide to [`ff`]]");
    check_shape(&skill, &[("guide", "")]).unwrap();
}

#[test]
fn skill_gate_requires_valid_link_titles() {
    let broken = LINKED_SKILL.replace("guide.md)", "guide.md old)");
    let error = check_shape(&broken, &[("guide", "")]).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("references/guide.md is not linked")
    );

    let titled = LINKED_SKILL.replace("guide.md)", "guide.md \"Read this guide\")");
    check_shape(&titled, &[("guide", "")]).unwrap();
}

#[test]
fn skill_gate_resolves_reference_style_links() {
    let skill = LINKED_SKILL.replace(
        "[Guide](references/guide.md)",
        "Read [the guide][guide].\n\n[guide]: references/guide.md",
    );
    check_shape(&skill, &[("guide", "")]).unwrap();
    let error = check_shape(&skill, &[]).unwrap_err();
    assert_eq!(
        error.to_string(),
        "SKILL.md:7: references/guide.md is not bundled"
    );
}

#[test]
fn skill_gate_does_not_count_links_inside_code() {
    let example = "`[guide](references/guide.md)`\n```text\n[guide](references/guide.md)\n```";
    let skill = LINKED_SKILL.replace("[Guide](references/guide.md)", example);
    let error = check_shape(&skill, &[("guide", "")]).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("references/guide.md is not linked")
    );
}

#[test]
fn skill_gate_checks_front_matter() {
    for (skill, detail) in [
        (
            LINKED_SKILL.replace("name: fast-forward", "name: other"),
            "name must be fast-forward",
        ),
        (
            LINKED_SKILL.replace("description:", "extra: forbidden\ndescription:"),
            "unexpected front matter key",
        ),
        (
            LINKED_SKILL.replace("description: Make a song.\n", ""),
            "missing front matter key",
        ),
    ] {
        let error = check_shape(&skill, &[("guide", "")]).unwrap_err();
        assert!(error.to_string().contains(detail), "{error}");
    }
}
