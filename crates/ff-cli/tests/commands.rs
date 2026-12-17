//! Exercise the registered command surface through the headless binary.

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

use ff_core::registry;
use hound::WavReader;
use insta_cmd::assert_cmd_snapshot;
use serde_json::Value;
use tempfile::tempdir;

#[path = "support/home.rs"]
mod home;

const BIN: &str = env!("CARGO_BIN_EXE_fast-forward");

fn fast_forward(dir: &Path, args: &[&str]) -> Command {
    let mut command = home::command_in_home(BIN, dir);
    command
        .env("HOME", dir.join("home"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_RUNTIME_DIR", dir.join("run"))
        .env("TMPDIR", dir)
        .env("CLAP_PATH", "")
        .env("FF_TEST_CLAP_SYSTEM_ROOT", dir.join("system"))
        .args(args);
    command
}

fn ok(args: &[&str], output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn run(dir: &Path, args: &[&str]) -> Vec<u8> {
    ok(
        args,
        fast_forward(dir, args)
            .output()
            .expect("test binary can run"),
    )
}

fn edit(dir: &Path, args: &[&str]) -> Vec<u8> {
    run(dir, &[&["-p", "song.ffp"], args].concat())
}

#[path = "support/project.rs"]
mod fixture;
#[path = "support/tones.rs"]
mod tones;

fn project(dir: &Path) {
    fixture::save_empty(&dir.join("song.ffp"));
    edit(dir, &["track", "add", "lead"]);
}

fn batch(dir: &Path, input: &str) -> Output {
    let mut child = fast_forward(dir, &["-p", "song.ffp", "batch", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("test binary can run");
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(input.as_bytes())
        .expect("test input fits in the pipe");
    child.wait_with_output().expect("test binary exits")
}

#[test]
fn all_ab_commands_refuse_disk_mode() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    project(dir);
    let file = dir.join("song.ffp");
    let original = fs::read(&file).unwrap();
    for ab in [
        &["start", "Mix"][..],
        &["switch", "a"],
        &["match", "on"],
        &["keep"],
        &["discard"],
        &["status"],
    ] {
        let args = [&["-p", "song.ffp", "ab"][..], ab, &["--json"]].concat();
        let output = fast_forward(dir, &args).output().unwrap();
        assert!(!output.status.success(), "{args:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["code"], "ab_live_only");
        assert_eq!(error["error"]["hint"], "Drop -p to use it live.");
    }
    assert_eq!(fs::read(file).unwrap(), original);
}

#[test]
fn generate_lists_available_models_without_a_runtime_or_song() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let models: Value =
        serde_json::from_slice(&run(dir, &["generate", "models", "--json"])).unwrap();
    let model = &models["models"][0];
    assert_eq!(model["id"], "stable-audio-3-medium");
    assert_eq!(model["name"], "Stable Audio 3 Medium");
    assert!(model["license"].as_str().unwrap().contains("Stability AI"));
    assert_eq!(model["max_seconds"], 380.0);
}

#[test]
fn generate_models_dir_reports_the_default_without_creating_it() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let cache = dir.join("cache");
    let default = cache.join("fast-forward/models");
    let args = ["generate", "models-dir", "--json"];
    let reply: Value = serde_json::from_slice(&run(dir, &args)).unwrap();
    assert_eq!(
        reply,
        serde_json::json!({"path": default, "configured": false, "exists": false})
    );
    assert!(!cache.exists());
}

#[test]
fn generate_models_dir_persists_relative_paths_and_resets() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let models = dir.join("my models");
    let config = dir.join("config");
    let cache = dir.join("cache");
    let setting = config.join("fast-forward/models-dir");
    fs::create_dir(&models).unwrap();
    let models = models.canonicalize().unwrap();
    let command = |extra: &[&str]| {
        let args = [&["generate", "models-dir"][..], extra].concat();
        fast_forward(dir, &args)
            .env("XDG_CONFIG_HOME", &config)
            .output()
            .unwrap()
    };
    let report = |extra: &[&str]| -> Value {
        let args = [extra, &["--json"]].concat();
        serde_json::from_slice(&ok(&args, command(&args))).unwrap()
    };

    let configured = serde_json::json!({"path": models, "configured": true, "exists": true});
    assert_eq!(report(&["./my models"]), configured);
    assert_eq!(
        fs::read_to_string(&setting).unwrap(),
        models.to_str().unwrap()
    );
    let text = ok(&[], command(&[]));
    assert_eq!(
        text,
        format!("{} (configured, exists)\n", models.display()).as_bytes()
    );

    let rejected = command(&["./my models", "--reset", "--json"]);
    assert!(!rejected.status.success());
    let error: Value = serde_json::from_slice(&rejected.stderr).unwrap();
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--reset")
    );
    assert_eq!(report(&[]), configured);

    fs::remove_dir(&models).unwrap();
    assert_eq!(
        report(&[]),
        serde_json::json!({"path": models, "configured": true, "exists": false})
    );
    let default = serde_json::json!({"path": cache.join("fast-forward/models"), "configured": false, "exists": false});
    assert_eq!(report(&["--reset"]), default);
    assert_eq!(report(&["--reset"]), default);
    assert!(!setting.exists());
}

#[test]
fn generate_models_dir_uses_home_when_xdg_directories_are_unset() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let args = ["generate", "models-dir", ".", "--json"];
    let command = |args: &[&str]| {
        fast_forward(dir, args)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_CACHE_HOME")
            .output()
            .unwrap()
    };
    ok(&args, command(&args));
    assert!(dir.join("home/.config/fast-forward/models-dir").is_file());
    let args = ["generate", "models-dir", "--reset", "--json"];
    let reply: Value = serde_json::from_slice(&ok(&args, command(&args))).unwrap();
    assert_eq!(
        reply["path"],
        dir.join("home/.cache/fast-forward/models")
            .to_str()
            .unwrap()
    );
}

#[test]
fn generate_checks_arguments_before_inference() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    project(dir);
    fs::write(dir.join("not-a-folder"), "").unwrap();
    let args = [
        "generate",
        "--model",
        "stable-audio-3-medium",
        "--prompt",
        "one part",
    ];
    for (extra, message) in [
        (&[][..], "--seconds and --out"),
        (
            &["--bars", "16", "--out", "take.wav"][..],
            "--seconds and --out",
        ),
        (&["--seconds", "1", "--out", "take.mp3"][..], "WAV"),
        (
            &["--seconds", "1", "--out", "missing/take.wav"][..],
            "--out requires an existing directory: missing",
        ),
        (
            &["--seconds", "1", "--out", "not-a-folder/take.wav"][..],
            "--out requires an existing directory: not-a-folder",
        ),
        (&["--seconds", "381", "--out", "take.wav"][..], "380"),
        (&["--seed", "-1"][..], "integer"),
        (&["--cfg", "0.5"][..], "cfg"),
        (
            &["-p", "song.ffp", "--seconds", "1", "--out", "take.wav"][..],
            "--bars, --track and --start",
        ),
        (
            &[
                "-p", "song.ffp", "--bars", "16", "--track", "t1", "--start", "8",
            ][..],
            "note track",
        ),
    ] {
        let output = fast_forward(dir, &[&args[..], extra, &["--json"]].concat())
            .env("ORT_DYLIB_PATH", dir.join("no-runtime.so"))
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert_eq!(output.stdout, b"");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert!(
            error["error"]["message"]
                .as_str()
                .unwrap()
                .contains(message),
            "{extra:?}: {error}"
        );
    }
    assert!(!dir.join("take.wav").exists());
    assert!(!dir.join("audio").exists());
}

#[test]
fn plugin_show_requires_a_running_session_even_with_a_project_argument() {
    let temp = tempdir().unwrap();
    for prefix in [&[][..], &["-p", "missing.ffp"][..]] {
        let args = [prefix, &["plugin", "show", "t1", "--json"]].concat();
        let output = fast_forward(temp.path(), &args).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(output.stdout, b"");
        let data: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(data["error"]["code"], "plugin_live_only");
        let hint = data["error"]["hint"].as_str().unwrap();
        assert!(hint.contains(if prefix.is_empty() {
            "fast-forward serve"
        } else {
            "Drop -p"
        }));
    }
}

#[test]
fn command_catalog_snapshots() {
    // The catalog doesn't use HOME or XDG; keep temp paths out of snapshot metadata.
    let mut catalog = Command::new(BIN);
    catalog.arg("commands");
    assert_cmd_snapshot!("commands_text", catalog);
    assert_cmd_snapshot!("commands_json", catalog.arg("--json"));
}

#[test]
fn command_list_and_generated_help_match_the_registry() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let list: Value = serde_json::from_slice(&run(dir, &["commands", "--json"])).unwrap();
    let commands = list["commands"].as_array().unwrap();
    assert_eq!(commands.len(), registry().len());
    for (name, kind, example) in [
        (
            "automation set",
            "edit",
            "fast-forward automation set t1 volume 32 -60",
        ),
        (
            "automation remove",
            "edit",
            "fast-forward automation remove t1 volume 32",
        ),
        (
            "automation clear",
            "edit",
            "fast-forward automation clear t1 volume --from 8 --to 24",
        ),
        (
            "automation list",
            "query",
            "fast-forward automation list t1 --at 16",
        ),
    ] {
        let command = commands
            .iter()
            .find(|command| command["name"] == name)
            .unwrap();
        assert_eq!(command["kind"], kind);
        assert_eq!(command["example"], example);
        assert_eq!(command["needs_app"], false);
    }
    let audio = commands
        .iter()
        .find(|entry| entry["name"] == "audio info")
        .unwrap();
    assert_eq!(audio["kind"], "query");
    assert_eq!(audio["needs_app"], false);
    let volume = commands
        .iter()
        .find(|entry| entry["name"] == "track volume")
        .unwrap();
    assert_eq!(volume["params"][1]["min"], -60.0);
    assert_eq!(volume["params"][1]["unit"], "dB");
    assert_eq!(volume["undoable"], true);
    for command in commands.iter().filter(|entry| {
        let name = entry["name"]
            .as_str()
            .expect("registered command has a name");
        (name.starts_with("return ") && name != "return add") || name.starts_with("send ")
    }) {
        let index = usize::from(command["name"].as_str().unwrap().starts_with("send "));
        assert_eq!(command["params"][index]["name"], "return");
        assert_eq!(command["params"][index]["type"], "return_id");
    }
    let nested = String::from_utf8(run(dir, &["return", "effect", "--help"])).unwrap();
    assert!(nested.contains("fast-forward return effect add r1 delay"));

    let insert = |verb: &str| {
        let name = format!("track insert {verb}");
        commands
            .iter()
            .find(|command| command["name"] == name)
            .unwrap()
    };
    assert_eq!(insert("list")["kind"], "query");
    assert_eq!(
        insert("add")["params"][1]["values"],
        serde_json::json!(["eq", "compressor", "clap"])
    );
    let dynamics = insert("compressor");
    assert_eq!(dynamics["undoable"], true);
    assert_eq!(dynamics["needs_app"], false);
    assert_eq!(dynamics["params"][1]["type"], "insert_id");
    assert_eq!(dynamics["params"][2]["unit"], "dBFS");
    assert_eq!(dynamics["params"][7]["type"], "track_or_internal");
    assert_eq!(
        dynamics["params"][7]["values"],
        serde_json::json!(["internal"])
    );
    let leaf = String::from_utf8(run(dir, &["track", "insert", "compressor", "--help"])).unwrap();
    assert!(leaf.contains(dynamics["example"].as_str().unwrap()));
    assert!(leaf.contains("--detector <SOURCE>"));

    let group = String::from_utf8(run(dir, &["note", "--help"])).unwrap();
    for verb in ["add", "set", "remove", "clear", "list"] {
        assert!(
            group
                .lines()
                .any(|line| line.split_whitespace().next() == Some(verb))
        );
    }
    let meta = registry()
        .iter()
        .find(|entry| entry.name == "note add")
        .unwrap();
    assert!(group.contains(meta.example));
    let leaf = String::from_utf8(run(dir, &["note", "add", "--help"])).unwrap();
    assert!(leaf.contains(meta.example));
}

fn copy_tone(destination: &Path) {
    fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../ff-engine/tests/fixtures/tone-mono.wav"
        ),
        destination,
    )
    .expect("copy the fixture recording");
}

fn seed_preset_folder(dir: &Path, command: &str) {
    fs::create_dir(dir.join("presets")).expect("the example folder is new");
    if command.ends_with("remove") {
        let set: Vec<_> = "plugin preset folder set ff.fixture.folder ./presets"
            .split(' ')
            .collect();
        edit(dir, &set);
    }
}

fn seed_audio_for_example(dir: &Path, command: &str) {
    if command == "audio compare" {
        for file in ["before.wav", "after.wav"] {
            copy_tone(&dir.join(file));
        }
        return;
    }
    if matches!(
        command,
        "audio measure" | "audio tempo" | "audio scale" | "audio fundamental" | "tune detect"
    ) {
        copy_tone(&dir.join("take.wav"));
        if command == "tune detect" {
            edit(dir, &["audio", "import", "take.wav"]);
            edit(dir, &["audio", "import", "take.wav", "--start", "8"]);
        }
        return;
    }
    let (folder, file) = if command == "audio info" {
        ("drums", "kick.wav")
    } else {
        edit(dir, &["track", "add", "drums", "--audio"]);
        ("samples", "loop.wav")
    };
    fs::create_dir(dir.join(folder)).expect("fixture folder can be created");
    copy_tone(&dir.join(folder).join(file));
    if matches!(
        command,
        "audio offset"
            | "audio gain"
            | "audio source-tempo"
            | "audio swing"
            | "audio pitch"
            | "audio fade"
            | "audio crossfade"
    ) {
        for start in ["0", "4", "8", "12"] {
            edit(
                dir,
                &[
                    "audio",
                    "import",
                    "samples/loop.wav",
                    "--track",
                    "t2",
                    "--start",
                    start,
                    "--length",
                    "4",
                ],
            );
        }
    }
}

fn seed_inserts_for_example(dir: &Path, command: &str) {
    match command {
        "track insert move" | "track insert remove" | "track insert bypass" | "track insert eq" => {
            edit(dir, &["track", "insert", "add", "t1", "eq"]);
            if command == "track insert move" {
                edit(dir, &["track", "insert", "add", "t1", "compressor"]);
            }
        }
        "track insert compressor" => {
            edit(dir, &["track", "add", "key", "--audio"]);
            edit(dir, &["track", "insert", "add", "t1", "compressor"]);
        }
        "plugin info" | "plugin preset list" | "plugin preset load" => {
            fs::create_dir(dir.join("system")).expect("fixture plugin directory can be created");
            fs::write(dir.join("system/fixture-live.clap"), [])
                .expect("fixture plugin marker can be created");
            let plugin = if command == "plugin info" {
                "ff.effect.latency"
            } else {
                "ff.effect"
            };
            edit(
                dir,
                &["track", "insert", "add", "t1", "clap", "--plugin", plugin],
            );
        }
        _ => {}
    }
}

fn seed_pitch_for_example(dir: &Path, command: &str) {
    if command == "tune set" {
        edit(dir, &["kit", "new", "beats"]);
        edit(dir, &["kit", "pad", "set", "beats", "C2", "factory:init"]);
        edit(dir, &["track", "patch", "t1", "beats"]);
        edit(dir, &["scale", "set", "D", "minor"]);
    } else if matches!(command, "scale detect" | "scale report") {
        edit(dir, &["scale", "set", "C", "major"]);
    } else if command == "scale match" {
        edit(dir, &["scale", "set", "D", "minor"]);
        tones::write_chords_wav(&dir.join("loop.wav"), tones::E_MINOR, 1.0, 48_000, 0.0);
        edit(dir, &["audio", "import", "loop.wav"]);
        edit(
            dir,
            &[
                "audio", "import", "loop.wav", "--track", "t2", "--start", "8",
            ],
        );
    } else if matches!(command, "scale clear" | "scale check" | "scale fix") {
        edit(dir, &["scale", "set", "D", "minor"]);
        if command != "scale clear" {
            edit(dir, &["note", "set", "n1", "--pitch", "D#4"]);
        }
    }
}

fn seed_bus_for_example(dir: &Path, group: &str, command: &str) {
    if matches!(group, "return" | "send") && command != "return add" {
        edit(dir, &["return", "add", "verb", "--effect", "reverb"]);
    }
    if command.starts_with("master effect ") && command != "master effect add" {
        edit(dir, &["master", "effect", "add", "eq"]);
    }
    match command {
        "send remove" => drop(edit(dir, &["send", "set", "t1", "r1", "-12"])),
        "return effect move" => drop(edit(dir, &["return", "effect", "add", "r1", "delay"])),
        "master effect move" => drop(edit(dir, &["master", "effect", "add", "compressor"])),
        _ => {}
    }
}

#[test]
fn each_registry_example_runs_against_a_fixture() {
    for spec in registry() {
        let example = spec
            .example
            .strip_prefix("fast-forward ")
            .unwrap_or_else(|| panic!("{} must use fast-forward: {}", spec.name, spec.example));
        let (group, _) = spec.parts();
        // Inference and commands that need the app or launcher have separate tests.
        if matches!(spec.name, "generate" | "serve") || spec.needs_app() || group == "launcher" {
            continue;
        }
        let temp = tempdir().unwrap();
        let dir = temp.path();
        project(dir);
        for (pitch, start) in [("C4", "0"), ("E4", "0"), ("G4", "0.25")] {
            edit(dir, &["note", "add", "t1", pitch, start, "1"]);
        }
        seed_bus_for_example(dir, group, spec.name);
        seed_inserts_for_example(dir, spec.name);
        seed_pitch_for_example(dir, spec.name);
        match spec.name {
            "import ableton" => fs::write(
                dir.join("set.als"),
                r#"<Ableton MinorVersion="11.0"><LiveSet><Tracks/><MasterTrack Id="0"/></LiveSet></Ableton>"#,
            ).unwrap(),
            "track move" => drop(edit(dir, &["track", "add", "second"])),
            "track plugin" | "plugin param list" | "plugin param get" | "plugin param set" => {
                fs::create_dir(dir.join("system")).unwrap();
                fs::write(dir.join("system/fixture.clap"), []).unwrap();
                if spec.name != "track plugin" {
                    edit(dir, &["track", "plugin", "t1", "ff.fixture"]);
                }
            }
            "audio compare" | "audio info" | "audio import" | "audio offset" | "audio gain"
            | "audio source-tempo" | "audio swing" | "audio pitch" | "audio fade"
            | "audio crossfade" | "audio measure" | "audio tempo" | "audio scale"
            | "audio fundamental" | "tune detect" => {
                seed_audio_for_example(dir, spec.name);
            }
            "clash" => drop(edit(dir, &["track", "add", "bass"])),
            "plugin preset folder set" | "plugin preset folder remove" => {
                seed_preset_folder(dir, spec.name);
            }
            "sample set" => {
                edit(dir, &["patch", "new", "mypad"]);
                edit(dir, &["block", "add", "mypad", "sampler"]);
                copy_tone(&dir.join("choir.wav"));
            }
            "automation remove" | "automation clear" | "automation move" | "automation enable" => {
                for beat in ["16", "32"] {
                    edit(dir, &["automation", "set", "t1", "volume", beat, "-12"]);
                }
            }
            "clip move" => {
                edit(dir, &["track", "add", "bass"]);
                edit(dir, &["clip", "add", "t1", "8", "4"]);
            }
            "kit show" | "kit rename" | "kit remove" | "kit pad set" | "kit pad remove"
            | "kit import" | "kit export" => {
                edit(dir, &["kit", "new", "beats"]);
                if spec.name == "kit pad remove" {
                    edit(dir, &["kit", "pad", "set", "beats", "C2", "init"]);
                }
                if spec.name == "kit import" {
                    edit(dir, &["kit", "export", "beats", "beats.json"]);
                }
            }
            "patch import" => {
                edit(dir, &["patch", "export", "init", "pad.json"]);
            }
            "patch remove" | "patch rename" | "block add" | "block remove" | "block set"
            | "cable add" | "cable remove" => {
                edit(dir, &["patch", "new", "mypad", "--from", "init"]);
                if spec.name != "block add" && matches!(group, "block" | "cable") {
                    edit(dir, &["block", "add", "mypad", "osc", "--id", "osc2"]);
                }
                if spec.name == "cable remove" {
                    edit(dir, &["cable", "add", "mypad", "osc2.out", "filter1.in"]);
                }
            }
            _ => {}
        }
        // The shell expands ~/ against home; use the fixture directory as home here.
        let args = example
            .split_whitespace()
            .map(|arg| arg.strip_prefix("~/").unwrap_or(arg))
            .collect::<Vec<_>>();
        if spec.name == "batch" {
            let output = ok(
                &args,
                batch(dir, "{\"cmd\":\"tempo set\",\"args\":{\"bpm\":100}}\n"),
            );
            let reply: Value = serde_json::from_slice(&output).unwrap();
            assert_eq!(reply["applied"], 1);
        } else if matches!(
            spec.name,
            "blocks" | "commands" | "project new" | "import ableton"
        ) {
            run(dir, &args);
        } else {
            edit(dir, &args);
        }
    }
}

#[test]
fn cli_edits_update_lists_loop_and_render() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    project(dir);
    let invalid = fast_forward(dir, &["-p", "song.ffp", "track", "volume", "t1", "9"])
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(1));
    assert!(
        String::from_utf8(invalid.stderr)
            .unwrap()
            .contains("volume must be between -60 and 6 dB")
    );
    edit(dir, &["track", "volume", "t1", "-6"]);
    edit(dir, &["note", "add", "t1", "C4", "0", "1"]);
    edit(dir, &["note", "add", "t1", "E4", "1", "1"]);
    edit(dir, &["note", "set", "n2", "--length", "0.5"]);
    let list = edit(dir, &["note", "list", "t1", "--json"]);
    let list: Value = serde_json::from_slice(&list).unwrap();
    assert_eq!(list["notes"][1]["length"], 0.5);
    let list = edit(dir, &["note", "list", "t1", "--from", "1", "--to", "2"]);
    let list = String::from_utf8(list).unwrap();
    assert!(!list.contains("n1"));
    assert!(list.contains("n2") && list.contains("0.5"));
    let tracks = String::from_utf8(edit(dir, &["track", "list"])).unwrap();
    assert_eq!(tracks.trim_end(), "t1  lead  -6.0 dB  C  1 clips  2 notes");
    edit(dir, &["loop", "set", "0", "4"]);
    edit(dir, &["loop", "on"]);
    let state: Value = serde_json::from_slice(&edit(dir, &["state", "--json"])).unwrap();
    assert_eq!(state["loop"]["on"], true);
    assert_eq!(state["loop"]["end"], 4.0);
    for silent in [true, false] {
        edit(dir, &["track", "mute", "t1"]);
        edit(dir, &["render", "out.wav"]);
        let signal = WavReader::open(dir.join("out.wav"))
            .unwrap()
            .samples::<f32>()
            .any(|sample| sample.expect("rendered sample decodes").abs() > 0.0);
        assert_eq!(signal, !silent);
    }
}

#[test]
fn clip_split_reports_both_ids_and_can_be_used_in_a_batch() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    project(dir);
    edit(dir, &["clip", "add", "t1", "0", "8"]);
    assert_eq!(
        edit(dir, &["clip", "split", "c1", "2"]),
        b"Split clip c1 into c1 and c2.\n"
    );
    let result: Value =
        serde_json::from_slice(&edit(dir, &["clip", "split", "c2", "4", "--json"])).unwrap();
    assert_eq!(result, serde_json::json!({"left":"c2","right":"c3"}));
    let input = concat!(
        "{\"cmd\":\"clip split\",\"args\":{\"clip\":\"c3\",\"beat\":6}}\n",
        "{\"cmd\":\"clip mute\",\"args\":{\"clip\":\"c4\"}}\n",
    );
    let result: Value = serde_json::from_slice(&ok(&["batch"], batch(dir, input))).unwrap();
    assert_eq!(result["applied"], 2);
    let project = ff_core::Project::load(&dir.join("song.ffp")).unwrap();
    assert!(project.clip("c4").unwrap().1.muted());
}

#[test]
fn a_batch_saves_once_or_leaves_the_file_untouched() {
    const ADD: &str = "{\"cmd\":\"note add\",\"args\":{\"track\":\"t1\",\"pitch\":\"C4\",\"start\":0,\"length\":1}}\n";
    const KIT: &str = "{\"cmd\":\"kit new\",\"args\":{\"name\":\"beats\"}}\n";
    let temp = tempdir().unwrap();
    let dir = temp.path();
    project(dir);
    let path = dir.join("song.ffp");
    let before = fs::read(&path).unwrap();
    for tail in [
        r#"{"cmd":"track remove","args":{"track":"t9"}}"#,
        r#"{"cmd":"note set","args":{"note":"n1"}}"#,
        r#"{"cmd":"state"}"#,
        r#"{"cmd":"kit pad remove","args":{"kit":"beats","note":36}}"#,
        "not JSON",
    ] {
        let output = batch(dir, &format!("# comment\n{KIT}{ADD}{tail}\n"));
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8(output.stderr).unwrap().contains("line 4"));
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    let output = ok(
        &["batch"],
        batch(dir, &format!("# comment\n\n{KIT}{}", ADD.repeat(64))),
    );
    let reply: Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(reply["applied"], 65);
    let kit: Value =
        serde_json::from_slice(&edit(dir, &["kit", "show", "beats", "--json"])).unwrap();
    assert_eq!(kit["pads"], serde_json::json!([]));
    let list: Value =
        serde_json::from_slice(&edit(dir, &["note", "list", "t1", "--json"])).unwrap();
    assert_eq!(list["notes"].as_array().unwrap().len(), 64);
}
