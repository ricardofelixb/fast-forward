//! Check the format and coverage of the M32 hardware captures.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::{fs, path::Path};

// PROTOCOL.md, M32 HID descriptor.
const INPUT_ID: u8 = 0x01;
const INPUTS: [&str; 5] = ["idle", "buttons", "knobs", "touch", "encoder"];
const OUTPUTS: [&str; 2] = ["leds", "screen"];

#[test]
#[ignore = "e17s14 must record the real M32 captures before enabling this test"]
fn m32_fixtures_match_protocol() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let directory = root.join("tests/fixtures/m32");
    let mut files = BTreeSet::new();
    let mut actions = BTreeSet::new();
    for entry in fs::read_dir(&directory).expect("M32 fixtures must be recorded") {
        let path = entry.unwrap().path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("hex") {
            continue;
        }
        let name = path.file_stem().unwrap().to_str().unwrap();
        let input = INPUTS.contains(&name);
        assert!(
            input || OUTPUTS.contains(&name),
            "unexpected fixture {name}"
        );
        files.insert(name.to_owned());

        let content = fs::read_to_string(&path).unwrap();
        let mut lines = content.lines();
        assert_eq!(lines.next(), Some("# model: M32"), "{name}");
        let direction = if input { "in" } else { "out" };
        assert_eq!(
            lines
                .next()
                .and_then(|line| line.strip_prefix("# direction: ")),
            Some(direction),
            "{name}"
        );
        let length: usize = lines
            .next()
            .and_then(|line| line.strip_prefix("# report-length: "))
            .unwrap()
            .parse()
            .unwrap();
        assert!(length > 0, "{name}: empty report length");
        let mut count = 0;
        while let Some(label) = lines.next() {
            let (control, action) = label
                .strip_prefix("# control: ")
                .and_then(|label| label.split_once(' '))
                .unwrap();
            assert!(!control.is_empty(), "{name}: empty control name");
            assert!(!action.is_empty(), "{name}: empty action name");
            let report: Vec<_> = lines
                .next()
                .unwrap()
                .split(' ')
                .map(|byte| {
                    assert!(
                        byte.len() == 2 && byte.bytes().all(|digit| digit.is_ascii_hexdigit()),
                        "{name}: invalid hex byte {byte}"
                    );
                    u8::from_str_radix(byte, 16).unwrap()
                })
                .collect();
            assert_eq!(report.len(), length, "{name}: {label}");
            if input {
                assert_eq!(report.first(), Some(&INPUT_ID), "{name}: {label}");
            }
            if matches!(name, "buttons" | "encoder") {
                actions.insert((control.to_owned(), action.to_owned()));
            }
            count += 1;
        }
        assert!(count > 0, "{name}: no reports");
    }
    let expected = INPUTS
        .into_iter()
        .chain(OUTPUTS)
        .map(str::to_owned)
        .collect();
    assert_eq!(files, expected, "M32 fixture files");

    let protocol = fs::read_to_string(root.join("PROTOCOL.md")).unwrap();
    let table = protocol
        .split_once("| Button | HID bit |")
        .expect("document the M32 button bits")
        .1;
    let buttons: Vec<_> = table
        .lines()
        .skip(2)
        .take_while(|line| line.starts_with('|'))
        .map(|row| row.split('|').nth(1).unwrap().trim().trim_matches('`'))
        .collect();
    assert!(!buttons.is_empty(), "document the M32 buttons");
    for button in buttons {
        for action in ["press", "release"] {
            assert!(
                actions.contains(&(button.to_owned(), action.to_owned())),
                "missing {button} {action}"
            );
        }
    }
}
