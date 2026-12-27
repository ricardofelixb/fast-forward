//! The bundled skill can be read without a session or project.
#![forbid(unsafe_code)]

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Seek, Write},
    os::unix::{
        fs::{DirBuilderExt, PermissionsExt, symlink},
        net::UnixListener,
    },
    path::Path,
    process::{Command, Stdio},
};

use anyhow::{Context, Result, ensure};
use ff_core::{Command as Operation, registry};
use ff_engine::{Session, audio::AudioOptions};
use hound::{SampleFormat, WavReader};
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use serde_json::Value;
use tempfile::tempdir;

#[path = "support/kick.rs"]
mod kick;
#[path = "support/live/server.rs"]
mod server;
#[path = "support/tones.rs"]
mod tones;

use server::Live;

fn fast_forward(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fast-forward"));
    command
        .current_dir(root)
        .env("HOME", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_RUNTIME_DIR", root.join("run"))
        .args(args);
    command
}

fn run(root: &Path, args: &[&str]) -> String {
    let output = fast_forward(root, args).output().expect("run fast-forward");
    assert!(
        output.status.success(),
        "fast-forward {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("CLI output is UTF-8")
}

fn marked_block(text: &str, marker: &str, language: &str) -> Result<String> {
    let mut events = Parser::new(text).into_offset_iter();
    events
        .find(|(event, range)| {
            matches!(event, Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) if &**info == language)
                && text.split_at(range.start).0.trim_end().lines().next_back() == Some(marker)
        })
        .with_context(|| format!("missing {language} block after {marker}"))?;
    let mut body = String::new();
    for (event, _) in events.take_while(|(event, _)| *event != Event::End(TagEnd::CodeBlock)) {
        if let Event::Text(chunk) = event {
            body.push_str(&chunk);
        }
    }
    Ok(body)
}

// Find redirection before shlex removes the syntax that makes a literal '<' an argument.
fn input_redirect(line: &str) -> Option<(&str, &str)> {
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
            '<' if quote.is_none() => {
                let (command, redirect) = line.split_at(index);
                return Some((command, redirect.split_at(1).1));
            }
            _ => {}
        }
    }
    None
}

fn run_example(root: &Path, text: &str, name: &str) -> Result<BTreeMap<String, String>> {
    run_example_checked(root, text, name, |_| {})
}

fn run_example_checked(
    root: &Path,
    text: &str,
    name: &str,
    check: impl FnOnce(&BTreeMap<String, String>),
) -> Result<BTreeMap<String, String>> {
    let (script, live) = match marked_block(text, &format!("<!-- run: {name} live -->"), "sh") {
        Ok(script) => (script, true),
        Err(_) => (
            marked_block(text, &format!("<!-- run: {name} -->"), "sh")?,
            false,
        ),
    };
    let runtime_dir = root.join("run");
    fs::DirBuilder::new().mode(0o700).create(&runtime_dir)?;
    let server = live.then(|| {
        run(root, &["project", "new", "song.ffp"]);
        let command = fast_forward(root, &["serve", "song.ffp", "--no-audio", "--no-midi"]);
        Live::spawn(command, &runtime_dir)
    });
    let replies = run_script(root, text, &script)?;
    ensure!(!replies.is_empty(), "example {name} has no commands");
    check(&replies);
    if let Some(mut server) = server {
        run(root, &["quit"]);
        let status = server.0.wait()?;
        ensure!(status.success(), "serve exited with {status}");
    }
    Ok(replies)
}

fn run_script(root: &Path, text: &str, script: &str) -> Result<BTreeMap<String, String>> {
    let mut replies = BTreeMap::new();
    for line in script
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        let (source, redirect) = input_redirect(line)
            .map_or((line, None), |(source, redirect)| (source, Some(redirect)));
        let words = shlex::split(source).with_context(|| format!("invalid command: {line}"))?;
        let Some((program, args)) = words.split_first() else {
            anyhow::bail!("expected a fast-forward command: {line}");
        };
        ensure!(
            program == "fast-forward",
            "expected a fast-forward command: {line}"
        );
        let args: Vec<_> = args.iter().map(String::as_str).collect();
        let mut command = fast_forward(root, &args);
        if let Some(redirect) = redirect {
            ensure!(
                input_redirect(redirect).is_none(),
                "extra input redirect: {line}"
            );
            let files =
                shlex::split(redirect).with_context(|| format!("invalid input file: {line}"))?;
            let [file] = files.as_slice() else {
                anyhow::bail!("expected one input file: {line}");
            };
            let body = marked_block(text, &format!("<!-- file: {file} -->"), "jsonl")?;
            let mut input = tempfile::tempfile_in(root)?;
            input.write_all(body.as_bytes())?;
            input.rewind()?;
            command.stdin(Stdio::from(input));
        } else {
            command.stdin(Stdio::null());
        }
        let output = command.output().with_context(|| format!("run {line}"))?;
        ensure!(
            output.status.success(),
            "{line}: {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        replies.insert(line.to_owned(), String::from_utf8(output.stdout)?);
    }
    Ok(replies)
}

#[test]
fn skill_workflow_runner_passes_a_marked_file_to_ff() {
    let text = r#"
<!-- run: demo -->
```sh
fast-forward project new 'my song.ffp'
fast-forward -p 'my song.ffp' track add '<'
fast-forward -p 'my song.ffp' batch --json < 'my edits.jsonl'
```

<!-- file: my edits.jsonl -->
```jsonl
{"cmd":"note add","args":{"track":"t1","pitch":"C4","start":0,"length":1}}
```
"#;
    let tmp = tempdir().unwrap();
    let replies = run_example(tmp.path(), text, "demo").unwrap();
    let reply: Value = serde_json::from_str(
        &replies["fast-forward -p 'my song.ffp' batch --json < 'my edits.jsonl'"],
    )
    .unwrap();
    assert_eq!(reply, serde_json::json!({"applied": 1}));
    let state: Value =
        serde_json::from_str(&run(tmp.path(), &["-p", "my song.ffp", "state", "--json"])).unwrap();
    assert_eq!(state["tracks"][2]["name"], "<");
}

#[test]
fn skill_workflow_prints_and_runs_first_draft() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let text = run(root, &["skill", "--reference", "workflow"]);
    let headings: Vec<_> = text
        .lines()
        .filter_map(|line| line.strip_prefix("## "))
        .collect();
    assert_eq!(
        headings,
        [
            "1. Brief",
            "2. Project",
            "3. Draft",
            "4. Listen",
            "5. Check",
            "6. Revise",
            "7. Export",
            "Worked example: First draft",
        ]
    );
    assert!(
        text.lines()
            .any(|line| line == "### What the checks do not prove")
    );
    assert!(text.lines().count() <= 200);
    let replies = run_example(root, &text, "first-draft").unwrap();
    let reply = |command: &str| -> Value { serde_json::from_str(&replies[command]).unwrap() };
    let clips = reply("fast-forward -p song.ffp clip list --json");
    let clips = clips["clips"].as_array().unwrap();
    assert_eq!(clips.len(), 3);
    for (clip, (id, track)) in clips.iter().zip([("c1", "t1"), ("c2", "t3"), ("c3", "t4")]) {
        assert_eq!(clip["id"], id);
        assert_eq!(clip["track"], track);
        assert_eq!(clip["notes"], 0);
    }

    let mix = reply("fast-forward -p song.ffp measure --json");
    assert_eq!(mix["silent"], false);
    assert_eq!(mix["clipped_samples"], 0);
    assert!(mix["peak_dbfs"].as_f64().unwrap() <= -1.0);
    assert!(mix["lufs"].is_number());
    assert!(mix["limiter_reduction_db"].is_number());

    let render =
        reply("fast-forward -p song.ffp render draft.wav --bits 24 --rate 44100 --tail 0.5 --json");
    assert_eq!(render["file"], "draft.wav");
    assert_eq!(render["bits"], "24");
    assert_eq!(render["rate"], 44_100);
    assert_eq!(render["clipped_samples"], 0);
    assert!(render["peak_dbfs"].as_f64().unwrap() <= -1.0);
    let info = reply("fast-forward audio info draft.wav --json");
    assert_eq!(info["format"], "wav");
    assert_eq!(info["rate"], 44_100);
    let draft = root.join("draft.wav");
    let wav = WavReader::open(&draft).unwrap();
    assert_eq!(wav.spec().sample_format, SampleFormat::Int);
    assert_eq!(wav.spec().bits_per_sample, 24);
    assert_eq!(wav.spec().sample_rate, 44_100);
    assert_eq!(info["frames"], wav.duration());
    let planned_seconds = 4.0 * 4.0 * 60.0 / 124.0 + 0.5;
    for seconds in [&render["duration_s"], &info["seconds"]] {
        assert!((seconds.as_f64().unwrap() - planned_seconds).abs() <= 1.0 / 44_100.0);
    }
    run(
        root,
        &[
            "-p",
            "song.ffp",
            "render",
            "again.wav",
            "--bits",
            "24",
            "--rate",
            "44100",
            "--tail",
            "0.5",
        ],
    );
    assert!(
        fs::read(draft).unwrap() == fs::read(root.join("again.wav")).unwrap(),
        "rerender differs from the draft"
    );
    assert_first_draft_tracks(root);
}

fn assert_first_draft_tracks(root: &Path) {
    let json = |args: &[&str]| -> Value {
        let args = [&["-p", "song.ffp", "--json"], args].concat();
        serde_json::from_str(&run(root, &args)).expect("fast-forward --json prints a JSON reply")
    };
    let state = json(&["state"]);
    assert_eq!(state["tempo"], 124.0);
    let tracks = state["tracks"]
        .as_array()
        .expect("state lists tracks")
        .iter()
        .filter(|track| {
            track["clips"].as_array().is_some_and(|clips| {
                clips.iter().any(|clip| {
                    clip["notes"]
                        .as_array()
                        .is_some_and(|notes| !notes.is_empty())
                })
            })
        })
        .collect::<Vec<_>>();
    assert_eq!(tracks.len(), 3);
    for (track, (id, patch)) in tracks.iter().zip([
        ("t1", "factory:drums"),
        ("t3", "factory:sub-bass"),
        ("t4", "factory:pad"),
    ]) {
        assert_eq!(track["id"], id);
        assert_eq!(track["patch"], patch);
        assert_eq!(json(&["measure", "--track", id])["silent"], false, "{id}");
    }
    let arrangement = json(&["clip", "list"]);
    let clips = arrangement["clips"]
        .as_array()
        .expect("clip list lists clips");
    assert_eq!(clips.len(), 4);
    for (clip, (id, loops)) in clips
        .iter()
        .zip([("c1", 4), ("c2", 2), ("c3", 1), ("c4", 1)])
    {
        assert_eq!(clip["id"], id);
        assert_eq!(clip["loops"], loops);
    }
}

#[test]
fn skill_workflow_rejects_missing_project_command_and_bad_batch_id() {
    let tmp = tempdir().unwrap();
    let text = run(tmp.path(), &["skill", "--reference", "workflow"]);
    for (from, to, diagnostics) in [
        (
            "fast-forward project new song.ffp\n",
            "",
            ["tempo set 124", "song.ffp"],
        ),
        (
            r#""track":"t4","pitch":"C4""#,
            r#""track":"t999","pitch":"C4""#,
            ["batch --json < notes.jsonl", "t999"],
        ),
    ] {
        let altered = text.replacen(from, to, 1);
        assert_ne!(altered, text);
        let tmp = tempdir().unwrap();
        let error = run_example(tmp.path(), &altered, "first-draft")
            .unwrap_err()
            .to_string();
        for diagnostic in diagnostics {
            assert!(error.contains(diagnostic), "{error}");
        }
    }
}

#[test]
fn skill_workflow_skill_summarizes_seven_steps() {
    let tmp = tempdir().unwrap();
    let skill = run(tmp.path(), &["skill"]);
    let (_, workflow) = skill.split_once("## From brief to export\n").unwrap();
    let (steps, _) = workflow.split_once("## ").unwrap();
    assert_eq!(steps.lines().filter(|line| !line.is_empty()).count(), 7);
    for (i, step) in steps.lines().filter(|line| !line.is_empty()).enumerate() {
        assert!(step.starts_with(&format!("{}. ", i + 1)), "{step}");
    }
    assert!(skill.contains("](references/workflow.md)"));
}

#[test]
fn skill_listening_teaches_text_only_fallback() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    assert!(run(root, &["skill"]).contains("](references/listening.md)"));
    let text = run(root, &["skill", "--reference", "listening"]);
    for rule in [
        "Before a creative audio edit",
        "After the edit, run the same range",
        "audio compare BEFORE.wav AFTER.wav",
        "ab start",
        "ab switch",
        "leave `ab keep` and `ab discard` to the user",
        "audio.file",
        "audio.mime_type",
        "I couldn't hear this here",
        "don't substitute reading the project, inspecting MIDI notes, or inferring an answer from measurements",
        "Ask the user to listen",
        "even if delivery or comparison fails",
        "15 minutes",
    ] {
        assert!(text.contains(rule), "missing listening rule: {rule}");
    }
}

#[test]
fn skill_session_prints_the_linked_guide() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let text = run(root, &["skill", "--reference", "session"]);
    let headings: Vec<_> = text
        .lines()
        .filter_map(|line| line.strip_prefix("## "))
        .collect();
    assert_eq!(
        headings,
        [
            "Find the project",
            "Start a session",
            "Check a Komplete Kontrol keyboard",
            "Record the user's playing",
            "Stay in step",
            "Leave mix edits ready for A/B review",
            "Save without discarding work",
            "Work on disk",
            "Worked example: Edit a live song",
        ]
    );
    assert!(run(root, &["skill"]).contains("](references/session.md)"));
}

#[test]
fn skill_session_runs_the_documented_live_edit() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let text = run(root, &["skill", "--reference", "session"]);
    let replies = run_example_checked(root, &text, "live-edit", |replies| {
        let before: Value = serde_json::from_str(&replies["fast-forward status --json"]).unwrap();
        assert_eq!(
            before["project_path"],
            root.join("song.ffp").to_str().unwrap()
        );
        assert_eq!(before["audio"], Value::Null);
        assert_eq!(before["midi"], Value::Null);
        assert!(before["transport"].is_object());

        let refusal = "song.ffp is open in the running app. Drop -p to edit it live.";
        assert!(text.contains(&format!("`{refusal}`")));
        let output = fast_forward(root, &["-p", "song.ffp", "tempo", "set", "99"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8(output.stderr).unwrap().contains(refusal));

        let after: Value = serde_json::from_str(&run(root, &["status", "--json"])).unwrap();
        assert_eq!(after["revision"], before["revision"].as_u64().unwrap() + 2);
        assert_eq!(
            after["undo_depth"],
            before["undo_depth"].as_u64().unwrap() + 2
        );
        assert_eq!(after["dirty"], false);

        assert_eq!(
            run(root, &["ab", "start", "Review mix"]),
            "A/B: Review mix. Auditioning B.\n"
        );
        let switched: Value =
            serde_json::from_str(&run(root, &["ab", "switch", "--json"])).unwrap();
        assert_eq!(
            switched,
            serde_json::json!({"active":true,"title":"Review mix","side":"a",
                "loudness_match":false,"match_gain_db":null})
        );
        assert_eq!(
            run(root, &["ab", "match", "on"]),
            "A/B: Review mix. Auditioning A.\nLoudness match on: +0.0 dB audition trim.\n"
        );
        let blocked = fast_forward(root, &["save", "--json"]).output().unwrap();
        assert_eq!(blocked.status.code(), Some(1));
        let error: Value = serde_json::from_slice(&blocked.stderr).unwrap();
        assert_eq!(error["error"]["code"], "ab_open");
        assert_eq!(run(root, &["ab", "discard"]), "Restored A.\n");
    })
    .unwrap();
    let live: Value = serde_json::from_str(&replies["fast-forward state --json"]).unwrap();
    assert_eq!(live["tempo"], 124.0);
    assert_eq!(live["tracks"][0]["name"], "Keys");

    let saved: Value =
        serde_json::from_str(&run(root, &["-p", "song.ffp", "state", "--json"])).unwrap();
    assert_eq!(saved["tempo"], live["tempo"]);
    assert_eq!(saved["tracks"], live["tracks"]);

    assert!(!root.join("run/fast-forward/ff.sock").exists());
    let not_running = "Fast Forward is not running";
    assert!(text.contains(&format!("`{not_running}`")));
    let status = fast_forward(root, &["status"]).output().unwrap();
    assert_eq!(status.status.code(), Some(1));
    assert!(
        String::from_utf8(status.stderr)
            .unwrap()
            .contains(not_running)
    );
}

#[test]
fn skill_sound_prints_the_linked_guide_and_word_table() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let text = run(root, &["skill", "--reference", "sound-and-mix"]);
    let headings: Vec<_> = text
        .lines()
        .filter_map(|line| line.strip_prefix("## "))
        .collect();
    assert_eq!(
        headings,
        [
            "Find a sound",
            "Installed CLAP effects",
            "Edit a sound",
            "Reuse sounds in other songs",
            "From words to edits",
            "Check a mix against a reference",
            "What the reading proves",
            "Audio clips and tempo",
            "Worked example: Darker bass",
        ]
    );
    assert!(
        text.lines()
            .any(|line| line == "### Qualify Outer Space 2 on a desktop")
    );
    assert!(run(root, &["skill"]).contains("](references/sound-and-mix.md)"));

    let rows: Vec<_> = text
        .lines()
        .filter(|line| line.starts_with("| "))
        .skip(1) // Table header.
        .collect();
    assert_eq!(rows.len(), 9);
    for row in rows {
        assert!(row.contains("`fast-forward "), "{row}");
    }

    let send = text.find("fast-forward send set t1 r1 -6\n```").unwrap();
    let lookup = text
        .find("fast-forward plugin param list i1 --find feedback --json")
        .unwrap();
    let info = text
        .find("```sh\nfast-forward plugin info i1 --json")
        .unwrap();
    assert!(send < lookup && lookup < info);
}

#[test]
fn skill_sound_darkens_only_the_bass_in_the_worked_example() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let text = run(root, &["skill", "--reference", "sound-and-mix"]);
    let script = marked_block(&text, "<!-- run: darker-bass -->", "sh").unwrap();
    // Each phase has its own replies so the repeated measure commands don't overwrite the baseline.
    let cutoff = script
        .find("\nfast-forward -p song.ffp block set darkbass filter1.cutoff 120\n")
        .unwrap();
    let (before, after) = script.split_at(cutoff);
    let before = run_script(root, &text, before).unwrap();
    let after = run_script(root, &text, after).unwrap();
    let bass = "fast-forward -p song.ffp measure --track t3 --json";
    let other = "fast-forward -p song.ffp measure --track t4 --json";
    let brightness = |reply: &str| {
        let data: Value = serde_json::from_str(reply).unwrap();
        data["centroid_hz"].as_f64().unwrap()
    };
    let before_hz = brightness(&before[bass]);
    let after_hz = brightness(&after[bass]);
    assert!(after_hz < before_hz, "centroid: {before_hz} -> {after_hz}");
    assert!(brightness(&before[other]) > 0.0, "control track is silent");
    assert_eq!(after[other], before[other]);

    let listed: Value =
        serde_json::from_str(&after["fast-forward -p song.ffp patch list --origin project --json"])
            .unwrap();
    let copy = listed["patches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|patch| patch["id"] == "darkbass")
        .unwrap();
    assert_eq!(copy["origin"], "project");
    assert_eq!(copy["tracks"], serde_json::json!(["t3"]));
}

#[test]
fn skill_sound_factory_names_and_refusal_match_the_cli() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let text = run(root, &["skill", "--reference", "sound-and-mix"]);
    run(root, &["project", "new", "song.ffp"]);
    let output = fast_forward(
        root,
        &[
            "-p",
            "song.ffp",
            "block",
            "set",
            "factory:bass",
            "filter1.cutoff",
            "120",
        ],
    )
    .output()
    .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let refusal = "is a factory patch. Copy it first";
    assert!(text.contains(&format!("\"{refusal}\"")));
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains(&format!("factory:bass {refusal}")),
        "{error}"
    );

    let list = |kind| -> Value {
        serde_json::from_str(&run(root, &["-p", "song.ffp", kind, "list", "--json"])).unwrap()
    };
    let patches = list("patch");
    let kits = list("kit");
    let known: BTreeSet<_> = patches["patches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .chain(
            kits["kits"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["reference"].as_str().unwrap()),
        )
        .collect();
    let named: BTreeSet<_> = text
        .split(|ch: char| !ch.is_ascii_alphanumeric() && !matches!(ch, ':' | '-' | '_'))
        .filter(|word| word.starts_with("factory:") && *word != "factory:")
        .collect();
    assert!(!named.is_empty());
    for name in named {
        assert!(known.contains(name), "unknown factory sound: {name}");
    }
}

#[test]
fn skill_mixing_routes_instrumentals_with_or_without_a_reference() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let skill = run(root, &["skill"]);
    let workflow = run(root, &["skill", "--reference", "workflow"]);
    let mixing = run(root, &["skill", "--reference", "mixing"]);
    let sound = run(root, &["skill", "--reference", "sound-and-mix"]);
    let stems = run(root, &["skill", "--reference", "stems"]);

    assert!(stems.contains("--with numpy demucs -n htdemucs_ft"));
    let route = "mixing.md#original-instrumentals-for-singers";
    for (guide, prefix) in [(&skill, "references/"), (&workflow, "")] {
        let link = format!("]({prefix}{route})");
        let entry = guide.lines().find(|line| line.contains(&link)).unwrap();
        assert!(entry.contains("separate tracks"), "{entry}");
    }
    let section = mixing
        .split("\n## ")
        .find(|section| section.starts_with("Original instrumentals for singers\n"))
        .unwrap();
    for requirement in [
        "Before importing",
        "`~/Music/Fast Forward/<song>/`",
        "`audio/`",
        "Never overwrite existing work",
        "Use supplied multitracks",
        "With stereo alone, run [local Demucs](stems.md) with `htdemucs_ft`",
        "Ask before the first download",
        "separate labelled tracks for drums, bass and the remaining music",
        "Keep any music in `vocals.wav`",
        "Balance each track",
        "A/B the stem mix against the original at matched loudness",
        "report the project as incomplete",
        "all referenced audio files",
        "WAV and an externally encoded MP3 beside the `.ffp`",
        "Reopen the `.ffp`",
        "original is muted",
        "each stem is active",
    ] {
        assert!(section.contains(requirement), "missing: {requirement}");
    }
    for fallback in ["work in stereo", "keep the original active"] {
        assert!(!section.contains(fallback), "stereo fallback: {fallback}");
    }
    assert!(section.contains("](sound-and-mix.md#check-a-mix-against-a-reference)"));
    for guide in [section, sound.as_str()] {
        assert!(guide.contains("List the files in `~/Music/References`"));
        assert!(guide.contains("name the reference you compared"));
        assert!(guide.contains("explain why you used the original"));
    }
    assert!(sound.contains("One good match is enough"));
    assert!(sound.contains("use the original mix as your baseline"));
    for guide in [&workflow, &mixing, &sound] {
        assert!(!guide.contains("2 to 3 reference tracks"));
    }
}

#[test]
fn skill_mixing_runs_the_documented_role_balance() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let text = run(root, &["skill", "--reference", "mixing"]);
    let replies = run_example(root, &text, "drums-and-bass").unwrap();
    let reply = |command: &str| -> Value { serde_json::from_str(&replies[command]).unwrap() };
    let kick = reply(
        "fast-forward -p song.ffp measure --track t1 --pad Kick --from 0 --to 16 --tail 0 --json",
    );
    let clap = reply(
        "fast-forward -p song.ffp measure --track t1 --pad Clap --from 0 --to 16 --tail 0 --json",
    );
    let bass =
        reply("fast-forward -p song.ffp measure --track t3 --from 0 --to 16 --tail 0 --json");
    let kick_peak = kick["peak_dbfs"].as_f64().unwrap();
    let clap_gap = kick_peak - clap["peak_dbfs"].as_f64().unwrap();
    assert!((-10.0..=-8.0).contains(&kick_peak), "{kick}");
    assert!((3.0..=5.0).contains(&clap_gap), "{clap}");
    let rms_gap = kick["rms_dbfs"].as_f64().unwrap() - bass["rms_dbfs"].as_f64().unwrap();
    assert!(rms_gap.abs() <= 1.5, "{bass}");

    let mix = reply("fast-forward -p song.ffp measure --from 0 --to 16 --tail 0 --json");
    assert_eq!(mix["clipped_samples"], 0);
    assert!(mix["lufs"].is_number(), "{mix}");
    let reduction = mix["limiter_reduction_db"].as_f64().unwrap();
    assert!((-4.0..0.0).contains(&reduction), "{mix}");
}

#[test]
fn skill_mixing_carves_the_full_mix_around_the_bass() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let text = run(root, &["skill", "--reference", "mixing"]);
    let replies = run_example(root, &text, "carve-low-end").unwrap();
    let reply = |command: &str| -> Value { serde_json::from_str(&replies[command]).unwrap() };
    let cutoff = 120.0_f64;
    assert!(replies.contains_key(&format!(
        "fast-forward -p song.ffp track insert eq t3 i1 1 --shape high_pass --frequency-hz {cutoff} --slope 24"
    )));
    let before = reply("fast-forward -p song.ffp clash t3 t4 --to 16 --json");
    let after = reply("fast-forward -p song.ffp clash t3 t4 --from 0 --to 16 --json");
    assert!(
        before["ranges"].as_array().unwrap().iter().any(|range| {
            let upper_edge = range["high_hz"].as_f64().unwrap();
            range["low_hz"].as_f64().unwrap() < 200.0
                && (cutoff / upper_edge).log2().abs() <= 1.0 / 3.0
        }),
        "{before}"
    );

    let mut shared_lows = 0;
    for (a, b) in before["bands"]
        .as_array()
        .unwrap()
        .iter()
        .zip(after["bands"].as_array().unwrap())
    {
        assert_eq!(a["hz"], b["hz"]);
        if a["hz"].as_f64().unwrap() <= cutoff / 2.0
            && let Some(level) = a["a_db"].as_f64()
        {
            shared_lows += 1;
            assert!(
                b["a_db"].is_null() || level - b["a_db"].as_f64().unwrap() >= 12.0,
                "{a} -> {b}"
            );
        }
    }
    assert!(shared_lows > 0, "no shared lows before EQ");

    let spectrum = |track: &str, from: &str| {
        reply(&format!(
            "fast-forward -p song.ffp spectrum --track {track}{from} --to 16 --json"
        ))
    };
    let octave_down = |from| {
        let data = spectrum("t3", from);
        let target = cutoff / 2.0;
        let band = data["bands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|band| {
                band["low_hz"].as_f64().unwrap() <= target
                    && target < band["high_hz"].as_f64().unwrap()
            })
            .unwrap();
        band["level_db"].as_f64().unwrap()
    };
    let (dry_low, carved_low) = (octave_down(""), octave_down(" --from 0"));
    assert!(
        dry_low - carved_low >= 15.0,
        "full mix lows: {dry_low} -> {carved_low} dBFS"
    );

    // Clash levels use shared frames; solo spectra compare the bass over the whole section.
    let (dry_bass, carved_bass) = (spectrum("t4", ""), spectrum("t4", " --from 0"));
    for (a, b) in dry_bass["bands"]
        .as_array()
        .unwrap()
        .iter()
        .zip(carved_bass["bands"].as_array().unwrap())
    {
        assert_eq!(a["hz"], b["hz"]);
        match (a["level_db"].as_f64(), b["level_db"].as_f64()) {
            (Some(a), Some(b)) => assert!((a - b).abs() < 0.5, "bass band: {a} -> {b} dBFS"),
            _ => assert!(
                a["level_db"].is_null() && b["level_db"].is_null(),
                "{a} -> {b}"
            ),
        }
    }

    let mixer = reply("fast-forward -p song.ffp mixer --json");
    let full_mix = mixer["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|track| track["id"] == "t3")
        .unwrap();
    assert_eq!(full_mix["volume_db"], 0.0);
    assert_eq!(mixer["master"]["volume_db"], 0.0);
    let mix = reply("fast-forward -p song.ffp measure --from 0 --to 16 --tail 0 --json");
    assert_eq!(mix["clipped_samples"], 0);
}

#[test]
fn skill_targeted_prints_the_revision_loop() {
    let tmp = tempdir().unwrap();
    let text = run(tmp.path(), &["skill", "--reference", "targeted-edits"]);
    for command in [
        "fast-forward state --json > before.json",
        "fast-forward render before.wav",
        "fast-forward state --json > after.json",
        "fast-forward render after.wav",
        "diff before.json after.json",
        "fast-forward audio compare before.wav after.wav --json",
    ] {
        assert!(text.contains(command), "revision loop is missing {command}");
    }
}

fn run_mix_automation_example(name: &str) -> Result<BTreeMap<String, String>> {
    let tmp = tempdir()?;
    let root = tmp.path();
    let text = run(root, &["skill", "--reference", "mix-automation"]);
    run_example(root, &text, name)
}

#[test]
fn skill_mix_automation_sweeps_the_low_end_out_before_the_drop() {
    let replies = run_mix_automation_example("sweep-into-drop").unwrap();
    let low = |command| {
        let data: Value = serde_json::from_str(&replies[command]).unwrap();
        data["low_db"].as_f64().expect("low-band energy")
    };
    let first = low("fast-forward -p song.ffp measure --track t1 --from 0 --to 4 --tail 0 --json");
    let last = low("fast-forward -p song.ffp measure --track t1 --from 28 --to 32 --tail 0 --json");
    let drop = low("fast-forward -p song.ffp measure --track t1 --from 32 --to 36 --tail 0 --json");
    assert!(first - last >= 12.0, "low band: {first} -> {last} dB");
    assert!(
        (first - drop).abs() <= 2.0,
        "low band: {first} -> {drop} dB"
    );
}

#[test]
fn skill_mix_automation_rides_follow_section_density() {
    let replies = run_mix_automation_example("ride-by-density").unwrap();
    let spread = |command| {
        let data: Value = serde_json::from_str(&replies[command]).unwrap();
        let sections = data["sections"].as_array().unwrap();
        assert_eq!(sections.len(), 3, "{data}");
        let mut levels = Vec::new();
        for (section, (start, end)) in
            sections
                .iter()
                .zip([(0.0, 16.0), (16.0, 32.0), (32.0, 48.0)])
        {
            assert_eq!(section["start"], start);
            assert_eq!(section["end"], end);
            levels.push(section["mix"]["rms_dbfs"].as_f64().expect("section RMS"));
        }
        levels.sort_by(f64::total_cmp);
        levels[2] - levels[0]
    };
    let before = spread("fast-forward -p song.ffp overview --to 48 --json");
    let after = spread("fast-forward -p song.ffp overview --from 0 --to 48 --json");
    assert!(after < before, "section RMS spread: {before} -> {after} dB");
}

#[test]
fn skill_mix_automation_throws_the_delay_before_the_change() {
    let replies = run_mix_automation_example("delay-throw").unwrap();
    let overview: Value =
        serde_json::from_str(&replies["fast-forward -p song.ffp overview --json"]).unwrap();
    assert_eq!(overview["sections"][1]["start"], 16.0, "{overview}");
    let rms = |command| {
        let data: Value = serde_json::from_str(&replies[command]).unwrap();
        data["rms_dbfs"].as_f64().expect("return RMS")
    };
    let bar = rms("fast-forward -p song.ffp measure --return r1 --from 11 --to 15 --tail 0 --json");
    let beat =
        rms("fast-forward -p song.ffp measure --return r1 --from 14 --to 15 --tail 0 --json");
    let throw =
        rms("fast-forward -p song.ffp measure --return r1 --from 15 --to 16 --tail 0 --json");
    assert!(throw - beat >= 20.0, "return RMS: {beat} -> {throw} dBFS");
    assert!(throw > bar, "return RMS: {bar} -> {throw} dBFS");
    let feedback: Value = serde_json::from_str(
        &replies["fast-forward -p song.ffp automation list r1 --target delay1.feedback --at 15.5 --json"],
    ).unwrap();
    let lane = &feedback["tracks"][0]["lanes"][0];
    assert_eq!(lane["value"], 0.55);
    assert_eq!(lane["points"][0]["value"], 0.35);
    assert_eq!(lane["points"][2]["value"], 0.35);
}

#[test]
fn skill_mix_automation_reads_and_disables_a_master_ride() {
    let replies = run_mix_automation_example("master-ride").unwrap();
    let report = |suffix: &str| {
        serde_json::from_str::<Value>(&replies[&format!("fast-forward -p song.ffp {suffix}")])
            .unwrap()
    };
    let list = report("automation list master --target volume --at 6 --json");
    assert_eq!(list["tracks"][0]["id"], "master");
    assert_eq!(list["tracks"][0]["lanes"][0]["value"], -3.0);
    let disabled = report("automation list master --target volume --at 12 --json");
    let lane = &disabled["tracks"][0]["lanes"][0];
    assert_eq!(lane["status"], "off");
    assert_eq!(lane["value"], 0.0);
    assert_eq!(lane["points"][1]["beat"], 12.0);
}

#[test]
fn skill_mix_automation_ducks_only_where_the_kick_plays() {
    let replies = run_mix_automation_example("section-ducking").unwrap();
    let levels = |command| {
        let data: Value = serde_json::from_str(&replies[command]).unwrap();
        let rms = data["rms_dbfs"].as_f64().expect("bass RMS");
        let peak = data["peak_dbfs"].as_f64().expect("bass peak");
        (rms, peak - rms)
    };
    let (kick_rms, kick_crest) =
        levels("fast-forward -p song.ffp measure --track t3 --from 0 --to 16 --tail 0 --json");
    let (break_rms, break_crest) =
        levels("fast-forward -p song.ffp measure --track t3 --from 16 --to 32 --tail 0 --json");
    assert!(
        break_rms - kick_rms >= 2.0,
        "bass RMS: {kick_rms} -> {break_rms} dBFS"
    );
    assert!(
        kick_crest > break_crest,
        "bass peak to RMS: {kick_crest} -> {break_crest} dB"
    );
}

fn run_targeted_example(root: &Path, name: &str) -> Result<[BTreeMap<String, String>; 2]> {
    let text = run(root, &["skill", "--reference", "targeted-edits"]);
    let script = marked_block(&text, &format!("<!-- run: {name} -->"), "sh")?;
    // Both phases print the same state and measure commands, so keep their replies separate.
    let render = "fast-forward -p song.ffp render before.wav --to 64 --tail 0\n";
    let boundary = script.find(render).context("missing baseline render")? + render.len();
    let (before, after) = script.split_at(boundary);
    Ok([
        run_script(root, &text, before)?,
        run_script(root, &text, after)?,
    ])
}

const TARGETED_COMPARE: &str = "fast-forward -p song.ffp audio compare before.wav after.wav --json";

#[test]
fn skill_targeted_dips_only_bar_nine_without_replacing_notes() {
    let tmp = tempdir().unwrap();
    let [before, after] = run_targeted_example(tmp.path(), "drop-drums-keep-ids").unwrap();
    let mix: Value = serde_json::from_str(&after[TARGETED_COMPARE]).unwrap();
    assert_eq!(mix["windows"], 16);
    let changed = mix["changed"].as_array().unwrap();
    assert_eq!(changed.len(), 1, "{mix}");
    assert_eq!(changed[0]["from"], 32.0);
    assert_eq!(changed[0]["to"], 36.0);

    let bass = "fast-forward -p song.ffp measure --track t3 --json";
    let bass_before: Value = serde_json::from_str(&before[bass]).unwrap();
    assert_eq!(bass_before["silent"], false);
    assert_eq!(before[bass], after[bass]);

    let drums = "fast-forward -p song.ffp measure --track t1 --from 32 --to 36 --tail 0 --json";
    let drums_before: Value = serde_json::from_str(&before[drums]).unwrap();
    let drums_after: Value = serde_json::from_str(&after[drums]).unwrap();
    let drop =
        drums_before["peak_dbfs"].as_f64().unwrap() - drums_after["peak_dbfs"].as_f64().unwrap();
    assert!((drop - 60.0).abs() < 0.01, "drum peak fell by {drop} dB");

    let state = "fast-forward -p song.ffp state --json";
    let before: Value = serde_json::from_str(&before[state]).unwrap();
    let mut after: Value = serde_json::from_str(&after[state]).unwrap();
    assert_eq!(after["tracks"][0]["id"], "t1");
    assert_ne!(
        before["tracks"][0]["automation"],
        after["tracks"][0]["automation"]
    );
    after["tracks"][0]["automation"] = before["tracks"][0]["automation"].clone();
    assert_eq!(before, after);
}

#[test]
fn skill_targeted_splits_out_bar_nine() {
    let tmp = tempdir().unwrap();
    let [before, after] = run_targeted_example(tmp.path(), "drop-drums-remove").unwrap();
    let drums = "fast-forward -p song.ffp measure --track t1 --from 32 --to 36 --tail 0 --json";
    let drum_bar = |output: &str| -> Value { serde_json::from_str(output).unwrap() };
    assert_eq!(drum_bar(&before[drums])["silent"], false);
    assert_eq!(drum_bar(&after[drums])["silent"], true);

    let mix: Value = serde_json::from_str(&after[TARGETED_COMPARE]).unwrap();
    assert_eq!(mix["windows"], 16);
    let changed = mix["changed"].as_array().unwrap();
    let removed = changed.iter().find(|row| row["from"] == 32.0).unwrap();
    assert_eq!(removed["to"], 36.0);
    assert!(removed["level_change_db"].as_f64().unwrap() < 0.0);
    for row in changed.iter().filter(|row| row["from"] != 32.0) {
        assert!(
            row["level_change_db"].as_f64().unwrap().abs() <= 0.5,
            "{row}"
        );
    }
}

#[test]
fn skill_generation_guide_uses_the_song_instead_of_a_fixed_prompt() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let skill = run(root, &["skill"]);
    assert!(skill.contains("](references/generation.md)"));
    let text = run(root, &["skill", "--reference", "generation"]);
    assert!(text.contains("TrackType: Instrument"));
    assert!(text.contains("song's BPM"));
    assert!(text.contains("--prompt \"$PROMPT\""));
    assert!(text.contains("cannot sing words"));
}

#[test]
fn skill_scale_fixes_one_bass_note_and_matches_the_loop() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let text = run(root, &["skill", "--reference", "scale"]);
    tones::write_chords_wav(&root.join("e-minor.wav"), tones::E_MINOR, 1.0, 48_000, 15.0);

    run_example_checked(root, &text, "match-loop", |replies| {
        let reply = |line: &str| -> Value { serde_json::from_str(&replies[line]).unwrap() };
        let initial = reply("fast-forward -p song.ffp scale check --json");
        let bass = initial["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["track"] == "t3")
            .unwrap();
        let flagged: Vec<_> = bass["off_scale"]
            .as_array()
            .unwrap()
            .iter()
            .map(|note| note["note"].as_str().unwrap())
            .collect();
        assert_eq!(flagged, ["n2", "n3"]);
        let fixed = reply("fast-forward -p song.ffp scale fix t3 n2 --json");
        assert_eq!(
            fixed["fixed"],
            serde_json::json!([{"note": "n2", "from": "D#2", "to": "D2"}])
        );
        let check = reply("fast-forward -p song.ffp scale check t3 --json");
        assert_eq!(
            check["tracks"][0]["off_scale"],
            serde_json::json!([bass["off_scale"][1]])
        );

        let file = reply("fast-forward audio scale e-minor.wav --json");
        assert_eq!(file["name"], "E minor");
        let before = reply("fast-forward -p song.ffp scale detect c2 --json");
        assert_eq!(before["name"], "E minor");
        assert_eq!(before["match"], "clash");
        let matched = reply("fast-forward -p song.ffp scale match c2 --json");
        assert_eq!(
            matched["detected"],
            serde_json::json!({"root": "F", "mode": "minor"})
        );
        let pitch = matched["pitch_cents"].as_i64().unwrap();
        assert!((pitch + 215).abs() <= 5, "{matched}");
        assert_eq!(matched["delta_cents"], pitch - 85);
        let clips = reply("fast-forward -p song.ffp clip list --json");
        assert_eq!(clips["clips"][1]["id"], "c2");
        assert_eq!(clips["clips"][1]["pitch_cents"], pitch);
        let report = reply("fast-forward -p song.ffp scale report --json");
        let after = report["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["target"] == "c2")
            .unwrap();
        assert_eq!(after["name"], "D minor");
        assert_eq!(after["match"], "same");
        assert!(
            after["tuning_cents"].as_i64().unwrap().abs() <= 5,
            "{after}"
        );
    })
    .unwrap();
}

#[test]
fn skill_scale_tunes_the_kick_to_the_nearest_root() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let text = run(root, &["skill", "--reference", "scale"]);
    kick::write_kick_wav(&root.join("kick.wav"));

    run_example_checked(root, &text, "tune-kick", |replies| {
        let reply = |line: &str| -> Value { serde_json::from_str(&replies[line]).unwrap() };
        let before = reply("fast-forward audio fundamental kick.wav --json");
        assert_eq!(before["note"], "A1");
        assert!(before["cents"].as_f64().unwrap().abs() <= 10.0, "{before}");
        let tuned = reply("fast-forward -p kick.ffp tune set c1 --to root --json");
        assert_eq!(tuned["target"], "c1");
        assert_eq!(tuned["to_note"], "D2");
        assert!(
            (tuned["pitch_cents"].as_i64().unwrap() - 500).abs() <= 5,
            "{tuned}"
        );
        let after = reply("fast-forward -p kick.ffp tune detect c1 --json");
        assert_eq!(after["note"], "D2");
        assert!(after["cents"].as_f64().unwrap().abs() <= 5.0, "{after}");
    })
    .unwrap();
}

const SHARED: &str = "home/.agents/skills/fast-forward";
const CLAUDE: &str = "home/.claude/skills/fast-forward";

fn install(root: &Path) -> Value {
    serde_json::from_str(&run(root, &["skill", "install", "--json"]))
        .expect("install reply is JSON")
}

#[test]
fn skill_install_writes_the_bundled_skill_and_references_once() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join(SHARED);
    let reply = install(root);
    let skill = dir.join("SKILL.md");
    assert_eq!(reply["skill"], skill.to_str().unwrap());
    assert_eq!(reply["changed"], true);
    assert_eq!(reply["claude"], "absent");
    assert_eq!(fs::read_to_string(skill).unwrap(), run(root, &["skill"]));
    assert!(!root.join("home/.claude").exists());
    assert!(!root.join("home/.pi").exists());

    let names: Vec<String> = serde_json::from_value(manifest(root)["references"].clone()).unwrap();
    assert!(names.iter().any(|name| name == "ableton-import"));
    assert!(names.iter().any(|name| name == "commands"));
    assert!(names.iter().any(|name| name == "controllers"));
    let mut files = vec!["SKILL.md".to_owned()];
    for name in names {
        let file = format!("references/{name}.md");
        assert_eq!(
            fs::read_to_string(dir.join(&file)).unwrap(),
            run(root, &["skill", "--reference", &name])
        );
        files.push(file);
    }
    assert_eq!(reply["files"], serde_json::json!(files));

    let modified = || {
        files
            .iter()
            .map(|file| fs::metadata(dir.join(file)).unwrap().modified().unwrap())
            .collect::<Vec<_>>()
    };
    let before = modified();
    assert_eq!(install(root)["changed"], false);
    assert_eq!(modified(), before);
    assert_eq!(
        run(root, &["skill", "install"]),
        format!("Already up to date: {}\n", dir.display())
    );
}

#[test]
fn skill_ableton_import_repairs_a_silent_track_using_the_installed_guide() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    fs::write(
        root.join("Demo Set.als"),
        r#"
<Ableton MinorVersion="11.0"><LiveSet><Tracks><MidiTrack Id="42">
<DeviceChain><MainSequencer><ClipTimeable><ArrangerAutomation><Events><MidiClip Id="1">
<CurrentStart Value="0"/><CurrentEnd Value="4"/>
<Loop><LoopStart Value="0"/><LoopEnd Value="4"/></Loop>
<Notes><KeyTracks><KeyTrack><MidiKey Value="60"/><Notes>
<MidiNoteEvent Time="0" Duration="1" Velocity="100" IsEnabled="true"/>
</Notes></KeyTrack></KeyTracks></Notes>
</MidiClip></Events></ArrangerAutomation></ClipTimeable></MainSequencer></DeviceChain>
</MidiTrack></Tracks><MasterTrack Id="0"/></LiveSet></Ableton>"#,
    )
    .unwrap();
    install(root);
    let text = fs::read_to_string(root.join(SHARED).join("references/ableton-import.md")).unwrap();
    run_example_checked(root, &text, "convert-and-repair", |replies| {
        let reply = |line: &str| -> Value { serde_json::from_str(&replies[line]).unwrap() };
        let result = reply("fast-forward import ableton 'Demo Set.als' --out converted --json");
        assert_eq!(result["loss"]["silent_instruments"], 1);
        let state = reply("fast-forward -p 'converted/Demo Set.ffp' state --json");
        assert_eq!(state["tracks"][0]["patch"], "factory:sub-bass");
        assert_eq!(state["tracks"][0]["clips"][0]["notes"][0]["pitch"], 60);
        assert!(root.join("repaired-t1.wav").is_file());
    })
    .unwrap();
}

#[test]
fn skill_install_links_claude_to_the_shared_skill() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join(SHARED);
    let link = root.join(CLAUDE);
    fs::create_dir_all(root.join("home/.claude")).unwrap();

    let reply = install(root);
    assert_eq!(reply["claude"], "linked");
    assert_eq!(reply["changed"], true);
    assert_eq!(
        fs::read_link(&link).unwrap(),
        Path::new("../../.agents/skills/fast-forward")
    );
    assert_eq!(link.canonicalize().unwrap(), dir.canonicalize().unwrap());
    let reply = install(root);
    assert_eq!(reply["claude"], "linked");
    assert_eq!(reply["changed"], false);
    assert_eq!(
        run(root, &["skill", "install"]),
        format!("Already up to date: {}\n", dir.display())
    );
}

#[test]
fn skill_install_links_from_a_symlinked_claude_directory() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let link = root.join(CLAUDE);
    fs::create_dir_all(root.join("home/dotfiles/claude")).unwrap();
    symlink("dotfiles/claude", root.join("home/.claude")).unwrap();

    let reply = install(root);
    assert_eq!(reply["claude"], "linked");
    assert_eq!(reply["changed"], true);
    assert!(fs::read_link(&link).unwrap().is_relative());
    assert_eq!(
        link.canonicalize().unwrap(),
        root.join(SHARED).canonicalize().unwrap()
    );
    let reply = install(root);
    assert_eq!(reply["claude"], "linked");
    assert_eq!(reply["changed"], false);
}

#[test]
fn skill_install_replaces_an_old_claude_link_even_when_only_the_link_changes() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join(SHARED);
    let link = root.join(CLAUDE);
    let old = root.join("old-skill");
    install(root);
    fs::create_dir(&old).unwrap();
    fs::write(old.join("SKILL.md"), "old skill").unwrap();
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    symlink(&old, &link).unwrap();

    let reply = install(root);
    assert_eq!(reply["claude"], "linked");
    assert_eq!(reply["changed"], true);
    assert_eq!(link.canonicalize().unwrap(), dir.canonicalize().unwrap());
    assert_eq!(
        fs::read_to_string(old.join("SKILL.md")).unwrap(),
        "old skill"
    );

    fs::remove_file(&link).unwrap();
    symlink("does-not-exist", &link).unwrap();
    assert_eq!(
        run(root, &["skill", "install"]),
        format!("Installed {}\nLinked {}\n", dir.display(), link.display())
    );
    assert_eq!(link.canonicalize().unwrap(), dir.canonicalize().unwrap());
}

#[test]
fn skill_install_keeps_a_real_claude_skill() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join(SHARED);
    let claude = root.join(CLAUDE);
    fs::create_dir_all(&claude).unwrap();
    let existing = claude.join("SKILL.md");
    fs::write(&existing, "custom skill").unwrap();

    let reply = install(root);
    assert_eq!(reply["claude"], "kept");
    assert_eq!(reply["changed"], true);
    assert!(!claude.is_symlink());
    assert_eq!(fs::read_to_string(existing).unwrap(), "custom skill");
    assert_eq!(install(root)["changed"], false);
    assert_eq!(
        run(root, &["skill", "install"]),
        format!(
            "Already up to date: {}\nLeft {} alone: it is not a link.\n",
            dir.display(),
            claude.display()
        )
    );
}

#[test]
fn skill_install_updates_edited_files_and_removes_only_stale_references() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join(SHARED);
    install(root);
    let inventory = dir.join("references/.ff-bundled");
    let current = fs::read_to_string(&inventory).unwrap();
    assert!(current.lines().any(|name| name == "commands.md"));
    fs::write(&inventory, format!("{current}\nold.md")).unwrap();
    fs::write(dir.join("references/old.md"), "old reference").unwrap();
    let notes = dir.join("references/my-recording-notes.md");
    fs::write(&notes, "personal notes").unwrap();
    fs::write(dir.join("scratch.md"), "keep me").unwrap();
    fs::write(dir.join("references/scratch.txt"), "keep me too").unwrap();

    assert_eq!(install(root)["changed"], true);
    assert!(!dir.join("references/old.md").exists());
    assert_eq!(fs::read_to_string(&inventory).unwrap(), current);
    assert_eq!(fs::read_to_string(&notes).unwrap(), "personal notes");
    assert_eq!(
        fs::read_to_string(dir.join("scratch.md")).unwrap(),
        "keep me"
    );
    assert_eq!(
        fs::read_to_string(dir.join("references/scratch.txt")).unwrap(),
        "keep me too"
    );

    let skill = dir.join("SKILL.md");
    fs::write(&skill, "edited skill").unwrap();
    assert_eq!(install(root)["changed"], true);
    assert_eq!(fs::read_to_string(skill).unwrap(), run(root, &["skill"]));
    assert_eq!(install(root)["changed"], false);
}

#[test]
fn skill_install_refuses_a_linked_destination() {
    for destination in [SHARED.to_owned(), format!("{SHARED}/references")] {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        let link = root.join(destination);
        let target = root.join("checkout");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("SKILL.md"), "development skill").unwrap();
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(&target, &link).unwrap();

        let output = fast_forward(root, &["skill", "install", "--json"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(output.stdout, b"");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["code"], "skill_linked");
        assert_eq!(fs::read_link(&link).unwrap(), target);
        assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
        assert_eq!(
            fs::read_to_string(target.join("SKILL.md")).unwrap(),
            "development skill"
        );
    }
}

#[test]
fn skill_install_requires_an_absolute_home() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    for home in [Some("relative"), None] {
        let mut command = fast_forward(root, &["skill", "install", "--json"]);
        if let Some(home) = home {
            command.env("HOME", home);
        } else {
            command.env_remove("HOME");
        }
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(output.stdout, b"");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        let hint = error["error"]["hint"].as_str().unwrap();
        assert!(hint.contains("HOME") && hint.contains("absolute"));
    }
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn skill_install_does_not_contact_the_session_socket() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join("run/fast-forward");
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let listener = UnixListener::bind(dir.join("ff.sock")).unwrap();
    listener.set_nonblocking(true).unwrap();

    assert_eq!(install(root)["changed"], true);
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
}

#[test]
fn skill_install_help_and_usage_errors_do_not_write() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let help = run(root, &["skill", "--help"]);
    assert!(help.contains("Print the bundled Fast Forward skill"));
    assert!(help.contains("--reference <NAME>"));
    assert!(help.contains("install"));
    assert!(help.contains("Example: fast-forward skill\n"));
    let help = run(root, &["skill", "install", "--help"]);
    assert!(help.contains("Example: fast-forward skill install"));
    for (args, message) in [
        (&["skill", "instal"][..], "'instal'"),
        (&["skill", "install", "extra"][..], "'extra'"),
        (
            &["skill", "--reference", "commands", "install"][..],
            "arguments for skill are not valid with skill install",
        ),
    ] {
        let output = fast_forward(root, args).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
        assert_eq!(output.stdout, b"");
        assert!(String::from_utf8(output.stderr).unwrap().contains(message));
    }
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn skill_install_is_cataloged_as_a_session_command_without_an_app() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let catalog: Value = serde_json::from_str(&run(root, &["commands", "--json"])).unwrap();
    let spec = catalog["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|command| command["name"] == "skill install")
        .unwrap();
    assert_eq!(spec["kind"], "session");
    assert_eq!(spec["needs_app"], false);
}

#[test]
fn skill_commands_matches_the_registry_and_catalog() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let text = run(root, &["skill", "--reference", "commands"]);
    let listing = run(root, &["commands"]);
    let catalog: Value = serde_json::from_str(&run(root, &["commands", "--json"])).unwrap();
    let catalog = catalog["commands"].as_array().unwrap();
    let entries: Vec<_> = text
        .split("\n### ")
        .skip(1)
        .map(|entry| entry.split_once('\n').expect("entry has a body"))
        .collect();
    assert_eq!(entries.len(), registry().len());
    assert!(!text.lines().any(|line| line.starts_with("@ ")));
    assert!(!text.contains("{{"));

    for spec in registry() {
        let bodies: Vec<_> = entries
            .iter()
            .filter_map(|&(name, body)| (name == spec.name).then_some(body))
            .collect();
        assert_eq!(bodies.len(), 1, "{} must have one entry", spec.name);
        let body = bodies[0];
        let data = catalog
            .iter()
            .find(|data| data["name"] == spec.name)
            .unwrap();
        let yes_no = |key: &str| if data[key] == true { "yes" } else { "no" };
        for line in [
            spec.summary.to_owned(),
            format!("Example: `{}`", spec.example),
            format!("Undoable: {}", yes_no("undoable")),
            format!("Live session required: {}", yes_no("needs_app")),
        ] {
            assert!(
                body.lines().any(|actual| actual == line),
                "{}: {line}",
                spec.name
            );
        }
        let usage = body
            .lines()
            .find_map(|line| line.strip_prefix("Usage: `")?.strip_suffix('`'))
            .unwrap();
        let row = format!("{usage}   {}", spec.summary);
        assert!(
            listing.lines().any(|line| line == row),
            "{}: {row}",
            spec.name
        );
    }

    assert!(text.contains(
        "- `bpm`: Beats per minute (type: `float`, min: `20.0`, max: `400.0`, unit: `BPM`)"
    ));
    assert!(text.contains(
        "- `vel`: MIDI velocity from 1 to 127 (type: `integer`, min: `1`, max: `127`, default: `100`)"
    ));
}

#[test]
fn skill_print_without_a_project_or_session() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("run")).unwrap();

    let output = run(root, &["skill"]);
    let version = run(root, &["--version"]);
    let version = version.trim_end().strip_prefix("fast-forward ").unwrap();
    assert!(output.starts_with("---\nname: fast-forward\n"));
    assert_eq!(output.matches(version).count(), 2);
    assert!(!output.contains("{{"));
    assert!(output.lines().count() <= 100);
    let front_matter = output.split("---\n").nth(1).unwrap();
    assert!(front_matter.contains(&format!("metadata:\n  version: \"{version}\"\n")));
    let description = front_matter
        .lines()
        .find_map(|line| line.strip_prefix("description: "))
        .unwrap();
    assert!(!description.is_empty() && description.chars().count() < 1024);
}

#[test]
fn skill_print_ignores_the_project_file() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("song.ffp"), "not a project").unwrap();
    assert_eq!(
        run(root, &["-p", "song.ffp", "skill"]),
        run(root, &["skill"])
    );
}

fn manifest(root: &Path) -> Value {
    serde_json::from_str(&run(root, &["skill", "--json"])).expect("skill manifest is JSON")
}

#[test]
fn skill_prints_linked_commands_and_scale_references() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let data = manifest(root);
    let skill = run(root, &["skill"]);
    let (_, references) = skill.split_once("## References\n").unwrap();
    for name in ["commands", "scale"] {
        assert!(
            data["references"]
                .as_array()
                .unwrap()
                .contains(&Value::from(name))
        );
        assert!(references.contains(&format!("](references/{name}.md)")));
        let plain = run(root, &["skill", "--reference", name]);
        let output = run(root, &["skill", "--reference", name, "--json"]);
        let reference: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(reference["reference"], name);
        assert_eq!(reference["text"], plain);
        if name == "commands" {
            assert!(plain.contains("](scale.md)"));
        }
    }
}

#[test]
fn skill_print_json_contains_the_same_markdown_and_sorted_references() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let data = manifest(root);
    assert_eq!(data["name"], "fast-forward");
    assert_eq!(data["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(data["skill"], run(root, &["skill"]));
    let names: Vec<String> = serde_json::from_value(data["references"].clone()).unwrap();
    assert!(names.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn skill_print_unknown_reference_reports_available_names() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let mut args = vec!["skill", "--reference", "nope"];
    let text = fast_forward(root, &args).output().unwrap();
    assert_eq!(text.status.code(), Some(1));
    assert_eq!(text.stdout, b"");
    let text = String::from_utf8(text.stderr).unwrap();
    assert!(text.contains("nope"));

    args.push("--json");
    let output = fast_forward(root, &args).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    let data: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(data["error"]["code"], "unknown_reference");
    let hint = data["error"]["hint"].as_str().unwrap();
    assert!(text.contains(hint));

    let names: Vec<String> = serde_json::from_value(manifest(root)["references"].clone()).unwrap();
    if names.is_empty() {
        assert!(hint.contains("no bundled references"), "{hint}");
    }
    for name in names {
        assert!(hint.contains(&name), "{hint}");
    }
}

#[test]
fn skill_print_is_cataloged_as_a_query_without_an_app() {
    let tmp = tempdir().unwrap();
    let output = run(tmp.path(), &["commands", "--json"]);
    let data: Value = serde_json::from_str(&output).unwrap();
    let skill = data["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|command| command["name"] == "skill")
        .unwrap();
    assert_eq!(skill["kind"], "query");
    assert_eq!(skill["needs_app"], false);
}

#[test]
fn skill_print_is_not_a_project_snapshot_query() {
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let command = Operation::parse_text("skill", &[]).unwrap();
    let error = handle.execute(command.into()).result.unwrap_err();
    assert_eq!(error.message, "skill does not run on a project snapshot.");
}
