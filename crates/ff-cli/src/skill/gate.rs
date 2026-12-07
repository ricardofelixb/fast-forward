use anyhow::Result;

use super::{REFERENCES, SOURCE};

#[derive(Debug, PartialEq, Eq)]
enum Example {
    Cli(String),
    Wire(String),
}

fn examples(_text: &str) -> Vec<(usize, Example)> {
    Vec::new()
}

fn check_commands(_file: &str, _text: &str) -> Result<()> {
    Ok(())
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
                cli("ff -p 'my song.ffp' track rename t1 'lead synth | rhythm' --json")
            ),
            (4, cli("ff state --json")),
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
        ("```sh\nff track volume \\\n  t1 999\n```", 2, "999"),
        ("`ff track mute <track>`", 1, "<track>"),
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
fn skill_gate_checks_bundled_commands() {
    check_commands("SKILL.md", SOURCE).unwrap();
    for &(name, source) in REFERENCES {
        check_commands(&format!("references/{name}.md"), source).unwrap();
    }
}
