//! Build, inspect and render a pad with the headless binary.
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use ff_core::{CatalogOrigin, Project};
use hound::WavReader;
use serde_json::Value;
use tempfile::tempdir;

fn ff(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ff"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("test binary can run")
}

fn run(dir: &Path, args: &[&str]) -> String {
    let output = ff(dir, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("the CLI prints UTF-8")
}

fn edit(dir: &Path, args: &[&str]) -> String {
    run(dir, &[&["-p", "song.ffp"], args].concat())
}

fn data(output: &str) -> Value {
    serde_json::from_str(output).expect("the CLI prints JSON")
}

#[test]
fn catalog_describes_defaults_modulation_and_builtin_endpoints() {
    let dir = tempdir().unwrap();
    let catalog = data(&run(dir.path(), &["blocks", "--json"]));
    let blocks = catalog["blocks"].as_array().unwrap();
    assert_eq!(blocks.len(), 10);
    assert_eq!(
        blocks
            .iter()
            .filter(|block| block["scope"] == "track")
            .count(),
        3
    );
    assert_eq!(blocks[0]["kind"], "osc");
    assert_eq!(blocks[0]["scope"], "voice");
    assert_eq!(catalog["endpoints"]["source"], "note.vel");
    assert_eq!(catalog["endpoints"]["sink"], "out.in");
    let filter = blocks.iter().find(|item| item["kind"] == "filter").unwrap();
    let cutoff = filter["params"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "cutoff")
        .unwrap();
    assert_eq!(cutoff["default"], 2000.0);
    assert_eq!(cutoff["unit"], "Hz");
    assert_eq!(cutoff["modulation"]["unit"], "semitones");
    assert!(run(dir.path(), &["blocks"]).contains("note.vel"));
    run(dir.path(), &["project", "new", "song.ffp"]);
    assert!(edit(dir.path(), &["patch", "show", "init"]).contains("filter1"));
}

#[test]
fn patch_list_counts_qualified_and_shadowing_tracks_separately() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    let file = dir.join("song.ffp");
    let mut project = data(&fs::read_to_string(&file).unwrap());
    project["patches"] = serde_json::json!([{ "name": "init", "blocks": [], "cables": [] }]);
    fs::write(&file, project.to_string()).unwrap();
    edit(dir, &["track", "add", "Local", "--patch", "init"]);
    edit(dir, &["track", "add", "Factory", "--patch", "factory:init"]);

    let list = data(&edit(dir, &["patch", "list", "--json"]));
    let rows = list["patches"].as_array().unwrap();
    for (factory, track) in [(true, "t2"), (false, "t1")] {
        let row = rows
            .iter()
            .find(|row| row["name"] == "init" && row["factory"] == factory)
            .unwrap();
        assert_eq!(row["tracks"], serde_json::json!([track]));
    }
}

#[test]
fn patch_list_uses_catalog_order_and_preserves_origin_labels() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    for name in ["z-pad", "a-pad"] {
        edit(dir, &["patch", "new", name]);
    }
    let project = Project::load(&dir.join("song.ffp")).unwrap();
    let expected = project
        .catalog()
        .map(|entry| (entry.id.name, entry.id.origin == CatalogOrigin::Factory))
        .collect::<Vec<_>>();
    let list = data(&edit(dir, &["patch", "list", "--json"]));
    let rows = list["patches"].as_array().unwrap();
    let actual = rows
        .iter()
        .map(|row| {
            (
                row["name"].as_str().unwrap(),
                row["factory"].as_bool().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(actual, expected);
}

#[test]
fn warm_pad_round_trips_and_renders() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    for command in [
        "track add keys",
        "patch new pad --from init",
        "block set pad osc1.wave saw",
        "block add pad osc --id osc2",
        "block set pad osc2.detune 9",
        "cable add pad osc2.out filter1.in",
        "block set pad filter1.cutoff 900",
        "block set pad env1.attack 0.6",
        "block set pad env1.release 1.8",
        "track patch t1 pad",
        "note add t1 C3 0 4",
    ] {
        edit(dir, &command.split_whitespace().collect::<Vec<_>>());
    }
    let pad = data(&edit(dir, &["patch", "show", "pad", "--json"]));
    let blocks = pad["blocks"].as_array().unwrap();
    assert_eq!(blocks.len(), 5);
    assert_eq!(blocks.iter().filter(|b| b["kind"] == "osc").count(), 2);
    assert_eq!(blocks[1]["params"]["cutoff"]["value"], 900.0);
    assert_eq!(blocks[1]["params"]["cutoff"]["unit"], "Hz");
    assert_eq!(blocks[4]["params"]["level"]["value"], 1.0);
    let text = edit(dir, &["patch", "show", "pad"]);
    assert!(text.contains("osc2.out → filter1.in"));
    assert!(text.contains("cutoff: 900 Hz"));
    let list = data(&edit(dir, &["patch", "list", "--json"]));
    let patches = list["patches"].as_array().unwrap();
    let assigned = patches.iter().find(|row| row["name"] == "pad").unwrap();
    assert_eq!(assigned["tracks"][0], "t1");
    let state = data(&edit(dir, &["state", "--json"]));
    assert_eq!(state["tracks"][0]["patch"], "pad");
    assert_eq!(state["patches"][0]["name"], "pad");

    edit(dir, &["render", "pad.wav"]);
    let mut audio = WavReader::open(dir.join("pad.wav")).unwrap();
    assert_eq!(audio.duration(), 182_400 + 4_800);
    assert!(
        audio
            .samples::<f32>()
            .any(|sample| sample.unwrap().abs() > 0.01)
    );

    edit(dir, &["patch", "new", "empty"]);
    assert!(edit(dir, &["patch", "show", "empty"]).contains("nothing reaches out.in"));
    let before = fs::read(dir.join("song.ffp")).unwrap();
    for (command, message) in [
        (
            "block set init osc1.wave sine",
            "init is a factory patch. Copy it first: ff patch new mypad --from init",
        ),
        (
            "block set warm-pad osc1.wave sine",
            "warm-pad is a factory patch. Copy it first: ff patch new mypad --from warm-pad",
        ),
        (
            "block add pad amp --id out",
            "block ID \"out\" is reserved for the built-in endpoint out.in",
        ),
        (
            "block add pad amp --id note",
            "block ID \"note\" is reserved for the built-in endpoint note.vel",
        ),
        (
            "cable add pad filter1.out filter1.in",
            "closes a loop: filter1 -> filter1",
        ),
        (
            "block set pad filter1.cutoff 99999",
            "cutoff must be between 20 and 20000 Hz",
        ),
    ] {
        let mut args = vec!["-p", "song.ffp"];
        args.extend(command.split_whitespace());
        let output = ff(dir, &args);
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8(output.stderr).unwrap().contains(message));
        assert_eq!(fs::read(dir.join("song.ffp")).unwrap(), before);
    }
}
