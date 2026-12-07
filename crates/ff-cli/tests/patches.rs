//! Build, inspect and render a pad with the headless binary.
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use ff_core::{CatalogOrigin, Project};
use hound::WavReader;
use serde_json::{Value, json};
use tempfile::tempdir;

#[path = "support/project.rs"]
mod fixture;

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
fn patch_list_counts_qualified_note_tracks_and_pads_separately() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let file = dir.join("song.ffp");
    fixture::save_empty(&file);
    let mut project = data(&fs::read_to_string(&file).unwrap());
    project["patches"] = serde_json::json!([{ "name": "init", "blocks": [], "cables": [] }]);
    fs::write(&file, project.to_string()).unwrap();
    edit(dir, &["track", "add", "Local", "--patch", "init"]);
    edit(dir, &["track", "add", "Factory", "--patch", "factory:init"]);
    edit(dir, &["track", "add", "Field", "--audio"]);
    edit(dir, &["track", "add", "Second local", "--patch", "init"]);

    for (kit, note, reference) in [
        ("z-beats", "36", "init"),
        ("a-beats", "41", "init"),
        ("a-beats", "40", "init"),
        ("a-beats", "42", "factory:init"),
    ] {
        if matches!(note, "36" | "41") {
            edit(dir, &["kit", "new", kit]);
        }
        edit(dir, &["kit", "pad", "set", kit, note, reference]);
    }
    let list = data(&edit(dir, &["patch", "list", "--search", "INIT", "--json"]));
    let rows = list["patches"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for (factory, tracks, reference, kits) in [
        (
            true,
            json!(["t2"]),
            "factory:init",
            json!([{"kit":"a-beats","note":42}]),
        ),
        (
            false,
            json!(["t1", "t4"]),
            "init",
            json!([
                {"kit":"a-beats","note":40}, {"kit":"a-beats","note":41}, {"kit":"z-beats","note":36}
            ]),
        ),
    ] {
        let row = rows
            .iter()
            .find(|row| row["name"] == "init" && row["factory"] == factory)
            .unwrap();
        assert_eq!(row["tracks"], tracks);
        assert_eq!(row["id"], reference);
        assert_eq!(row["reference"], reference);
        assert_eq!(row["kits"], kits);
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
fn kit_edits_on_disk_preserve_the_arrangement() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    fixture::save_empty(&dir.join("song.ffp"));
    let apply = |line: &str| edit(dir, &line.split_whitespace().collect::<Vec<_>>());
    for line in [
        "track add drums",
        "track add accents",
        "track add audio --audio",
        "note add t1 C2 0.25 0.5 --vel 71",
        "note add t2 D2 1 0.25 --vel 85",
        "clip loop c1 3",
        "kit new beats",
    ] {
        apply(line);
    }
    let show = |name| data(&edit(dir, &["kit", "show", name, "--json"]));
    assert_eq!(
        show("beats"),
        json!({
            "name":"beats", "reference":"beats", "origin":"project", "tracks":[], "pads":[]
        })
    );
    let arrangement = || {
        [
            apply("clip list --json"),
            apply("note list t1 --json"),
            apply("note list t2 --json"),
        ]
    };
    let before = arrangement();
    for line in [
        "kit pad set beats D2 init",
        "kit pad set beats C2 init --pitch C3 --label Kick",
        "kit pad set beats C2 pluck",
        "track patch t1 beats",
        "track patch t2 beats",
    ] {
        apply(line);
    }
    let shared = show("beats");
    assert_eq!(shared["tracks"], json!(["t1", "t2"]));
    assert_eq!(
        shared["pads"],
        json!([
            {"note":36,"patch":"pluck","pitch":48,"label":"Kick"},
            {"note":38,"patch":"init","pitch":60,"label":"init"}
        ])
    );
    apply("kit new copy --from beats");
    apply("track patch t2 copy");
    let original = show("beats");
    let copy = show("copy");
    assert_eq!(original["tracks"], json!(["t1"]));
    assert_eq!(copy["tracks"], json!(["t2"]));
    assert_eq!(original["pads"], copy["pads"]);
    let listed = data(&apply("kit list --json"));
    let project_kits: Vec<_> = listed["kits"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|kit| kit["origin"] == "project")
        .collect();
    assert_eq!(project_kits, [&original, &copy]);
    let text = apply("kit show beats");
    assert!(text.contains("beats (project): t1"));
    assert!(text.contains("36  \"Kick\" → pluck at MIDI 48"));
    assert_eq!(arrangement(), before);
    let file = dir.join("song.ffp");
    let saved = fs::read(&file).unwrap();
    assert_eq!(
        data(&apply("state --json"))["kits"],
        data(std::str::from_utf8(&saved).unwrap())["kits"]
    );
    let kit_hint = "fast-forward kit show beats";
    for (args, message) in [
        (
            &["kit", "pad", "set", "beats", "C2", "copy"][..],
            "not a patch",
        ),
        (&["track", "patch", "t3", "beats"], "audio track"),
        (
            &["track", "add", "bad", "--audio", "--patch", "beats"],
            "audio track",
        ),
        (&["kit", "remove", "beats"], "t1"),
        (&["block", "add", "beats", "osc"], kit_hint),
        (
            &["cable", "remove", "beats", "osc1.out", "filter1.in"],
            kit_hint,
        ),
    ] {
        let output = ff(dir, &[&["-p", "song.ffp"], args].concat());
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(message), "{error}");
        assert_eq!(fs::read(&file).unwrap(), saved);
    }
    apply("track add percussion --patch beats");
    assert_eq!(show("beats")["tracks"], json!(["t1", "t4"]));
}

#[test]
fn kit_file_round_trips_project_graphs_and_pad_targets() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    fixture::save_empty(&dir.join("song.ffp"));
    fixture::save_empty(&dir.join("target.ffp"));
    for line in [
        "patch new low-hit --from factory:init",
        "block set low-hit filter1.cutoff 900",
        "patch new high-hit --from factory:init",
        "block set high-hit filter1.cutoff 5600",
        "kit new beats",
        "kit pad set beats 36 low-hit --pitch C3 --label Low",
        "kit pad set beats 38 high-hit --pitch E4 --label High",
        "kit pad set beats 39 low-hit",
        "kit pad set beats 40 init",
    ] {
        edit(dir, &line.split_whitespace().collect::<Vec<_>>());
    }
    let reply = edit(dir, &["kit", "export", "beats", "kit.json", "--json"]);
    assert_eq!(data(&reply), json!({"file":"kit.json"}));
    let file = fs::read_to_string(dir.join("kit.json")).unwrap();
    let bundle = data(&file);
    assert_eq!(bundle["format"], "fast-forward-kit");
    assert_eq!(bundle["format_version"], 1);
    assert_eq!(bundle["patches"].as_array().unwrap().len(), 2);
    assert_eq!(bundle["kit"]["pads"][3]["patch"], "factory:init");

    let dest = |args: &[&str]| run(dir, &[&["-p", "target.ffp"], args].concat());
    dest(&["kit", "import", "kit.json", "--as", "other-beats"]);
    let original = data(&edit(dir, &["kit", "show", "beats", "--json"]));
    let imported = data(&dest(&["kit", "show", "other-beats", "--json"]));
    assert_eq!(imported["name"], "other-beats");
    assert_eq!(imported["pads"], original["pads"]);
    let source = Project::load(&dir.join("song.ffp")).unwrap();
    let target = Project::load(&dir.join("target.ffp")).unwrap();
    assert_eq!(target.kits()[0].pads()[3].patch, "factory:init");
    for patch in ["low-hit", "high-hit"] {
        assert_eq!(target.patch(patch).unwrap(), source.patch(patch).unwrap());
    }
}

#[test]
fn kit_import_rejects_collisions_atomically_and_reuses_identical_patches() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let target = dir.join("target.ffp");
    fixture::save_empty(&dir.join("song.ffp"));
    fixture::save_empty(&target);
    for line in [
        "patch new low-hit",
        "patch new high-hit --from init",
        "kit new beats",
        "kit pad set beats 36 low-hit",
        "kit pad set beats 38 high-hit",
        "kit export beats kit.json",
    ] {
        edit(dir, &line.split_whitespace().collect::<Vec<_>>());
    }
    let dest = |args: &[&str]| run(dir, &[&["-p", "target.ffp"], args].concat());
    let collision = |code: &str, name: &str| {
        let before = fs::read(&target).unwrap();
        let reply = ff(
            dir,
            &["-p", "target.ffp", "kit", "import", "kit.json", "--json"],
        );
        assert_eq!(reply.status.code(), Some(1));
        let error = data(std::str::from_utf8(&reply.stderr).unwrap());
        assert_eq!(error["error"]["code"], code);
        assert!(error["error"]["message"].as_str().unwrap().contains(name));
        assert_eq!(fs::read(&target).unwrap(), before);
    };

    dest(&["kit", "new", "beats"]);
    collision("kit_exists", "beats");
    dest(&["kit", "remove", "beats"]);
    dest(&["patch", "new", "high-hit"]);
    collision("patch_exists", "high-hit");
    dest(&["patch", "remove", "high-hit"]);
    dest(&["patch", "new", "high-hit", "--from", "init"]);
    dest(&["kit", "import", "kit.json"]);
    let project = Project::load(&target).unwrap();
    assert_eq!(project.patches().len(), 2);
    assert_eq!(project.kits()[0].name(), "beats");
}

#[test]
fn kit_import_rejects_invalid_headers_before_reading_the_payload() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let song = dir.join("song.ffp");
    fixture::save_empty(&song);
    let before = fs::read(&song).unwrap();
    for (format, version, message) in [
        ("fast-forward-patch", 1, "not a Fast Forward kit"),
        ("fast-forward-kit", 2, "unsupported kit format version 2"),
    ] {
        let file = json!({"format": format, "format_version": version});
        fs::write(dir.join("kit.json"), file.to_string()).unwrap();
        let reply = ff(
            dir,
            &["-p", "song.ffp", "kit", "import", "kit.json", "--json"],
        );
        assert_eq!(reply.status.code(), Some(1));
        let error = data(std::str::from_utf8(&reply.stderr).unwrap());
        assert_eq!(error["error"]["code"], "kit_file");
        assert!(
            error["error"]["message"]
                .as_str()
                .unwrap()
                .contains(message)
        );
        assert_eq!(fs::read(&song).unwrap(), before);
    }
}

#[test]
fn warm_pad_round_trips_and_renders() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["project", "new", "song.ffp"]);
    for command in [
        "track add keys",
        "patch new mypad --from init",
        "block set mypad osc1.wave saw",
        "block add mypad osc --id osc2",
        "block set mypad osc2.detune 9",
        "cable add mypad osc2.out filter1.in",
        "block set mypad filter1.cutoff 900",
        "block set mypad env1.attack 0.6",
        "block set mypad env1.release 1.8",
        "track patch t1 mypad",
        "note add t1 C3 0 4",
    ] {
        edit(dir, &command.split_whitespace().collect::<Vec<_>>());
    }
    let mypad = data(&edit(dir, &["patch", "show", "mypad", "--json"]));
    let blocks = mypad["blocks"].as_array().unwrap();
    assert_eq!(blocks.len(), 5);
    assert_eq!(blocks.iter().filter(|b| b["kind"] == "osc").count(), 2);
    assert_eq!(blocks[1]["params"]["cutoff"]["value"], 900.0);
    assert_eq!(blocks[1]["params"]["cutoff"]["unit"], "Hz");
    assert_eq!(blocks[4]["params"]["level"]["value"], 1.0);
    let text = edit(dir, &["patch", "show", "mypad"]);
    assert!(text.contains("osc2.out → filter1.in"));
    assert!(text.contains("cutoff: 900 Hz"));
    let list = data(&edit(dir, &["patch", "list", "--json"]));
    let patches = list["patches"].as_array().unwrap();
    let assigned = patches.iter().find(|row| row["name"] == "mypad").unwrap();
    assert_eq!(assigned["tracks"][0], "t1");
    let state = data(&edit(dir, &["state", "--json"]));
    assert_eq!(state["tracks"][0]["patch"], "mypad");
    assert_eq!(state["patches"][0]["name"], "mypad");

    edit(dir, &["render", "mypad.wav"]);
    let mut audio = WavReader::open(dir.join("mypad.wav")).unwrap();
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
            "init is a factory patch. Copy it first: fast-forward patch new mypad --from init",
        ),
        (
            "block set pad osc1.wave sine",
            "pad is a factory patch. Copy it first: fast-forward patch new mypad --from pad",
        ),
        (
            "block add mypad amp --id out",
            "block ID \"out\" is reserved for the built-in endpoint out.in",
        ),
        (
            "block add mypad amp --id note",
            "block ID \"note\" is reserved for the built-in endpoint note.vel",
        ),
        (
            "cable add mypad filter1.out filter1.in",
            "closes a loop: filter1 -> filter1",
        ),
        (
            "block set mypad filter1.cutoff 99999",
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
