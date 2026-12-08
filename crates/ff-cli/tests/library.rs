//! Search the catalog and use the IDs returned by the CLI.
#![forbid(unsafe_code)]

use std::{
    fs,
    path::Path,
    process::{Command, Output, Stdio},
};

use serde_json::{Value, json};

#[path = "support/project.rs"]
mod fixture;
#[path = "support/home.rs"]
mod home;
#[path = "support/live/server.rs"]
mod server;

fn cli(dir: &Path, args: &[&str]) -> Command {
    let mut command = home::command_in_home(env!("CARGO_BIN_EXE_ff"), dir);
    command.args(args);
    command
}

fn ff(dir: &Path, args: &[&str]) -> Output {
    cli(dir, args)
        .output()
        .expect("the CLI test binary can run")
}

fn text(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("the CLI prints UTF-8")
}

fn data(output: Output) -> Value {
    serde_json::from_str(&text(output)).expect("the CLI prints JSON")
}

#[test]
fn personal_patch_exports_and_imports_without_library_references() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("user-dirs.dirs"),
        "XDG_MUSIC_DIR=\"$HOME/My Music\"\n",
    )
    .unwrap();
    let sounds = dir.join("My Music/Fast Forward/Sounds");
    for file in ["source.ffp", "target.ffp"] {
        text(ff(dir, &["project", "new", file]));
    }
    let source = |args: &[&str]| ff(dir, &[&["-p", "source.ffp"][..], args].concat());
    let target = |args: &[&str]| ff(dir, &[&["-p", "target.ffp"][..], args].concat());
    text(source(&["patch", "new", "my-kick", "--from", "kick"]));
    assert!(!sounds.exists());
    let file = sounds.join("my-kick.json");
    let exported = data(source(&["patch", "export", "my-kick", "--json"]));
    assert_eq!(exported["file"], file.to_str().unwrap());
    let original = fs::read(&file).unwrap();
    let again = source(&["patch", "export", "my-kick"]);
    assert!(!again.status.success());
    assert!(String::from_utf8(again.stderr).unwrap().contains("Hint:"));
    assert_eq!(fs::read(&file).unwrap(), original);

    fs::write(sounds.join("broken.json"), "not even JSON").unwrap();
    let project_list = target(&["patch", "list", "--json"]);
    assert_eq!(String::from_utf8_lossy(&project_list.stderr), "");
    assert!(
        data(project_list)["patches"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["origin"] != "library")
    );
    let listed = target(&["patch", "list", "--origin", "library", "--json"]);
    assert!(String::from_utf8_lossy(&listed.stderr).contains("broken.json"));
    let rows = data(listed);
    assert_eq!(rows.as_object().unwrap().len(), 1);
    let rows = rows["patches"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], "library:my-kick");
    assert_eq!(rows[0]["origin"], "library");
    assert_eq!(rows[0]["kind"], "patch");
    assert_eq!(rows[0]["factory"], false);
    assert_eq!(rows[0]["category"], "drums");
    let mut shown = data(target(&["patch", "show", "library:my-kick", "--json"]));
    let shown = shown.as_object_mut().unwrap();
    assert_eq!(shown.remove("reference").unwrap(), "library:my-kick");
    assert_eq!(shown.remove("origin").unwrap(), "library");

    text(target(&["patch", "import", file.to_str().unwrap()]));
    fs::remove_file(file).unwrap();
    let imported = data(target(&["patch", "show", "my-kick", "--json"]));
    assert_eq!(imported.as_object().unwrap(), shown);
}

#[test]
fn library_exports_can_name_a_copy_without_renaming_the_source() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    text(ff(dir, &["project", "new", "song.ffp"]));
    let run = |args: &[&str]| ff(dir, &[&["-p", "song.ffp"][..], args].concat());
    for (kind, source) in [("patch", "factory:init"), ("kit", "factory:drums")] {
        let alias = format!("my-{kind}");
        let file = dir.join(format!("Music/Fast Forward/Sounds/{alias}.json"));
        let shown = data(run(&[kind, "show", source, "--json"]));
        let export = [kind, "export", source, "--as", &alias, "--json"];
        assert_eq!(data(run(&export))["file"], file.to_str().unwrap());
        let original = fs::read(&file).unwrap();
        let copy = data(run(&[kind, "show", &format!("library:{alias}"), "--json"]));
        assert_eq!(copy["name"], alias);
        if kind == "patch" {
            assert_eq!(copy["blocks"], shown["blocks"]);
            assert_eq!(copy["cables"], shown["cables"]);
        } else {
            let mut pads = shown["pads"].clone();
            for pad in pads.as_array_mut().unwrap() {
                pad["patch"] = json!(format!("factory:{}", pad["patch"].as_str().unwrap()));
            }
            assert_eq!(copy["pads"], pads);
        }
        let duplicate = run(&export);
        assert!(!duplicate.status.success());
        let error: Value = serde_json::from_slice(&duplicate.stderr).unwrap();
        assert_eq!(error["error"]["code"], "library_exists");
        assert_eq!(fs::read(&file).unwrap(), original);
        assert!(
            !run(&[kind, "export", source, "--as", "../escape"])
                .status
                .success()
        );
        assert!(
            !run(&[kind, "export", source, "out.json", "--as", &alias])
                .status
                .success()
        );
        assert!(!dir.join("out.json").exists());
        assert_eq!(data(run(&[kind, "show", source, "--json"])), shown);
    }
}

#[test]
fn replacing_library_exports_updates_the_sound_and_bundled_pad_patches() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    text(ff(dir, &["project", "new", "song.ffp"]));
    let run = |args: &[&str]| ff(dir, &[&["-p", "song.ffp"][..], args].concat());
    text(run(&["patch", "new", "hit", "--from", "kick"]));
    text(run(&["kit", "new", "room"]));
    text(run(&["kit", "pad", "set", "room", "36", "hit"]));
    let patch = ["patch", "export", "hit"];
    let kit = ["kit", "export", "room"];
    text(run(&patch));
    text(run(&kit));
    let sounds = dir.join("Music/Fast Forward/Sounds");
    fs::rename(sounds.join("hit.json"), sounds.join("renamed.json")).unwrap();
    text(run(&["block", "add", "hit", "osc", "--id", "extra"]));
    let updated = data(run(&["patch", "show", "hit", "--json"]));

    for (args, file) in [(patch, "renamed.json"), (kit, "room.json")] {
        let path = sounds.join(file);
        let original = fs::read(&path).unwrap();
        let duplicate = run(&args);
        assert!(!duplicate.status.success());
        assert!(String::from_utf8_lossy(&duplicate.stderr).contains("--replace"));
        assert_eq!(fs::read(&path).unwrap(), original);
        text(run(&[&args[..], &["--replace"]].concat()));
        assert_ne!(fs::read(&path).unwrap(), original);
        assert!(
            !run(&[&args[..], &["out.json", "--replace"]].concat())
                .status
                .success()
        );
        assert!(!dir.join("out.json").exists());
    }
    assert!(!sounds.join("hit.json").exists());
    let standalone = data(run(&["patch", "show", "library:hit", "--json"]));
    assert_eq!(standalone["blocks"], updated["blocks"]);
    text(ff(dir, &["project", "new", "target.ffp"]));
    let room = sounds.join("room.json");
    text(ff(
        dir,
        &["-p", "target.ffp", "kit", "import", room.to_str().unwrap()],
    ));
    let bundled = data(ff(
        dir,
        &["-p", "target.ffp", "patch", "show", "hit", "--json"],
    ));
    assert_eq!(bundled, updated);
}

#[test]
fn unreadable_library_file_requires_a_different_export_name() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    text(ff(dir, &["project", "new", "song.ffp"]));
    let sounds = dir.join("Music/Fast Forward/Sounds");
    fs::create_dir_all(&sounds).unwrap();
    let file = sounds.join("taken.json");
    fs::write(&file, "{broken").unwrap();
    for (kind, source) in [("patch", "factory:kick"), ("kit", "factory:drums")] {
        let args = [
            "-p", "song.ffp", kind, "export", source, "--as", "taken", "--json",
        ];
        for flags in [&[][..], &["--replace"]] {
            let rejected = ff(dir, &[&args[..], flags].concat());
            assert!(!rejected.status.success());
            let error: Value = serde_json::from_slice(&rejected.stderr).unwrap();
            let hint = error["error"]["hint"].as_str().unwrap();
            assert!(hint.contains("--as NAME"), "{hint}");
            assert!(!hint.contains("--replace"), "{hint}");
            assert_eq!(fs::read_to_string(&file).unwrap(), "{broken");
        }
        let plain = ff(dir, &args[..args.len() - 1]);
        assert!(!plain.status.success());
        let stderr = String::from_utf8_lossy(&plain.stderr);
        assert!(stderr.contains("Hint: Use --as NAME"), "{stderr}");
        assert!(!stderr.contains("--replace"), "{stderr}");
    }
}

#[test]
fn personal_patch_assignment_reuses_copies_and_keeps_the_song_self_contained() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    text(ff(dir, &["project", "new", "song.ffp"]));
    let run = |args: &[&str]| ff(dir, &[&["-p", "song.ffp"][..], args].concat());
    let exported = data(run(&["patch", "export", "kick", "--json"]));
    text(run(&["track", "patch", "t1", "kick"]));
    text(run(&["kit", "new", "local-kit"]));
    text(run(&["kit", "pad", "set", "local-kit", "36", "kick"]));

    text(run(&[
        "track",
        "add",
        "Personal",
        "--patch",
        "library:kick",
    ]));
    text(run(&[
        "kit",
        "pad",
        "set",
        "local-kit",
        "38",
        "library:kick",
    ]));
    text(run(&["track", "patch", "t3", "library:kick"]));
    let state = data(run(&["state", "--json"]));
    assert_eq!(state["patches"].as_array().unwrap().len(), 1);
    assert_eq!(state["patches"][0]["category"], "drums");
    assert_eq!(state["tracks"][0]["patch"], "factory:kick");
    assert_eq!(state["tracks"][2]["patch"], "kick");
    assert_eq!(state["kits"][0]["pads"][0]["patch"], "factory:kick");
    assert_eq!(state["kits"][0]["pads"][1]["patch"], "kick");

    text(run(&["block", "add", "kick", "osc", "--id", "extra"]));
    let before = fs::read(dir.join("song.ffp")).unwrap();
    let conflict = run(&["track", "patch", "t1", "library:kick", "--json"]);
    assert!(!conflict.status.success());
    let error: Value = serde_json::from_slice(&conflict.stderr).unwrap();
    assert_eq!(error["error"]["code"], "library_conflict");
    assert_eq!(
        error["error"]["hint"],
        "Rename the project sound and try again."
    );
    assert_eq!(fs::read(dir.join("song.ffp")).unwrap(), before);
    text(run(&["patch", "rename", "kick", "local-kick"]));
    text(run(&["track", "patch", "t1", "library:kick"]));

    let path = Path::new(exported["file"].as_str().unwrap());
    let renamed = path.with_file_name("not-the-sound-name.json");
    fs::rename(path, &renamed).unwrap();
    assert!(!run(&["kit", "remove", "library:kick"]).status.success());
    assert!(renamed.is_file());
    let before = fs::read(dir.join("song.ffp")).unwrap();
    text(run(&["patch", "remove", "library:kick"]));
    assert!(!renamed.exists());
    assert_eq!(fs::read(dir.join("song.ffp")).unwrap(), before);
    assert!(
        !fs::read_to_string(dir.join("song.ffp"))
            .unwrap()
            .contains("library:")
    );
    assert_eq!(
        data(run(&["state", "--json"]))["tracks"][0]["patch"],
        "kick"
    );
    assert_eq!(
        data(run(&["patch", "show", "kick", "--json"]))["name"],
        "kick"
    );
}

#[test]
fn personal_patch_assignment_batches_are_atomic_on_disk_and_live() {
    for live in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        text(ff(dir, &["project", "new", "song.ffp"]));
        text(ff(dir, &["-p", "song.ffp", "patch", "export", "kick"]));
        let _server = live.then(|| {
            server::Live::spawn(
                cli(dir, &["serve", "song.ffp", "--no-audio", "--no-midi"]),
                dir,
            )
        });
        let prefix = if live {
            &[][..]
        } else {
            &["-p", "song.ffp"][..]
        };
        let run = |args: &[&str]| ff(dir, &[prefix, args].concat());
        let state = || data(run(&["state", "--json"]));
        let batch = |input: &str| {
            let path = dir.join("batch.jsonl");
            fs::write(&path, input).expect("write batch input");
            cli(dir, &[prefix, &["batch", "--json"]].concat())
                .stdin(Stdio::from(fs::File::open(path).expect("open batch input")))
                .output()
                .expect("run batch")
        };
        let before = state();
        let remove = batch(r#"{"cmd":"patch remove","args":{"name":"library:kick"}}"#);
        assert!(!remove.status.success());
        assert!(
            String::from_utf8(remove.stderr)
                .unwrap()
                .contains("cannot be removed in a batch")
        );
        let edits = concat!(
            r#"{"cmd":"track patch","args":{"track":"t1","patch":"library:kick"}}"#,
            "\n",
            r#"{"cmd":"track add","args":{"name":"Personal","patch":"library:kick"}}"#,
            "\n",
            r#"{"cmd":"kit new","args":{"name":"local-kit"}}"#,
            "\n",
            r#"{"cmd":"kit pad set","args":{"kit":"local-kit","note":36,"patch":"library:kick"}}"#,
            "\n",
        );
        let bad = r#"{"cmd":"track patch","args":{"track":"t99","patch":"library:kick"}}"#;
        let failure = batch(&format!("{edits}{bad}"));
        assert!(!failure.status.success());
        let stderr = String::from_utf8(failure.stderr).unwrap();
        assert!(stderr.contains("line 5"), "{stderr}");
        assert_eq!(state(), before);
        assert_eq!(data(batch(edits))["applied"], 4);
        let after = state();
        assert_eq!(after["patches"].as_array().unwrap().len(), 1);
        assert_eq!(after["tracks"][0]["patch"], "kick");
        assert_eq!(after["tracks"][2]["patch"], "kick");
        assert_eq!(after["kits"][0]["pads"][0]["patch"], "kick");
        if live {
            text(run(&["undo"]));
            let undone = state();
            for key in ["patches", "tracks", "kits"] {
                assert_eq!(undone[key], before[key]);
            }
            text(run(&["track", "patch", "t1", "library:kick"]));
            assert_eq!(state()["tracks"][0]["patch"], "kick");
            text(run(&["undo"]));
            let undone = state();
            for key in ["patches", "tracks"] {
                assert_eq!(undone[key], before[key]);
            }
        }
    }
}

#[test]
fn personal_kit_bundles_patches_and_assigns_as_one_edit() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for file in ["source.ffp", "target.ffp"] {
        text(ff(dir, &["project", "new", file]));
    }
    let source = |args: &[&str]| ff(dir, &[&["-p", "source.ffp"][..], args].concat());
    text(source(&["patch", "new", "my-kick", "--from", "kick"]));
    text(source(&["patch", "new", "my-snare", "--from", "snare"]));
    text(source(&["kit", "new", "my-kit", "--from", "drums"]));
    text(source(&["kit", "pad", "set", "my-kit", "36", "my-kick"]));
    text(source(&["kit", "pad", "set", "my-kit", "38", "my-snare"]));
    text(source(&["kit", "pad", "set", "my-kit", "42", "closed-hat"]));
    let exported = data(source(&["kit", "export", "my-kit", "--json"]));
    let file = dir.join("Music/Fast Forward/Sounds/my-kit.json");
    assert_eq!(exported["file"], file.to_str().unwrap());
    let original = fs::read(&file).unwrap();
    let bundle: Value = serde_json::from_slice(&original).unwrap();
    assert_eq!(bundle["format"], "fast-forward-kit");
    assert_eq!(bundle["format_version"], 1);
    assert_eq!(bundle["patches"].as_array().unwrap().len(), 2);
    assert!(!source(&["kit", "export", "my-kit"]).status.success());
    assert_eq!(fs::read(&file).unwrap(), original);

    let _server = server::Live::spawn(
        cli(dir, &["serve", "target.ffp", "--no-audio", "--no-midi"]),
        dir,
    );
    let run = |args: &[&str]| ff(dir, args);
    let state = || data(run(&["state", "--json"]));
    let listed = data(run(&["patch", "list", "--origin", "library", "--json"]));
    let rows = listed["patches"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], "library:my-kit");
    assert_eq!(rows[0]["kind"], "kit");
    assert_eq!(rows[0]["category"], "drums");
    let kit = data(run(&["kit", "show", "library:my-kit", "--json"]));
    assert_eq!(kit["reference"], "library:my-kit");
    assert_eq!(kit["pads"][0]["patch"], "my-kick");
    assert_eq!(kit["pads"][4]["patch"], "factory:closed-hat");
    let kits = data(run(&["kit", "list", "--json"]));
    assert!(kits["kits"].as_array().unwrap().contains(&kit));

    // The first dependency is new and the second conflicts.
    text(run(&["patch", "new", "my-snare", "--from", "kick"]));
    let before = state();
    let conflict = run(&["track", "patch", "t1", "library:my-kit", "--json"]);
    assert!(!conflict.status.success());
    let error: Value = serde_json::from_slice(&conflict.stderr).unwrap();
    assert_eq!(error["error"]["code"], "library_conflict");
    assert_eq!(state(), before);
    text(run(&["patch", "rename", "my-snare", "local-snare"]));

    let before = state();
    text(run(&["track", "patch", "t1", "library:my-kit"]));
    text(run(&["undo"]));
    let undone = state();
    for key in ["tracks", "patches", "kits"] {
        assert_eq!(undone[key], before[key]);
    }
    text(run(&["track", "patch", "t1", "library:my-kit"]));
    text(run(&[
        "track",
        "add",
        "Personal",
        "--patch",
        "library:my-kit",
    ]));
    text(run(&["save"]));
    let before = state();
    text(run(&["kit", "remove", "library:my-kit"]));
    assert!(!file.exists());
    assert_eq!(state(), before);
    let song = data(ff(dir, &["-p", "target.ffp", "state", "--json"]));
    assert_eq!(song["tracks"][0]["patch"], "my-kit");
    assert_eq!(song["tracks"][2]["patch"], "my-kit");
    assert_eq!(song["patches"].as_array().unwrap().len(), 3);
    assert_eq!(song["kits"].as_array().unwrap().len(), 1);
    assert_eq!(song["kits"][0]["pads"], kit["pads"]);
    assert_eq!(song["kits"][0]["category"], "drums");
}

#[test]
fn search_intersects_filters_and_preserves_the_list_envelope() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    text(ff(dir, &["project", "new", "song.ffp"]));
    let list = |args: &[&str]| {
        ff(
            dir,
            &[&["-p", "song.ffp", "patch", "list"][..], args].concat(),
        )
    };
    let filters = [
        "--category",
        "pad",
        "--kind",
        "patch",
        "--origin",
        "factory",
        "--search",
        " \tPaD  vErB ",
    ];
    assert_eq!(
        data(list(&[&filters[..], &["--json"]].concat())),
        json!({"patches":[{
            "name":"pad", "factory":true, "tracks":[], "id":"factory:pad",
            "origin":"factory", "kind":"patch", "category":"pad", "tags":["triangle","reverb"],
            "preview":"melodic", "reference":"pad", "kits":[]
        }]})
    );
    assert_eq!(
        text(list(&filters)),
        "factory:pad  factory  patch  unused\n"
    );

    let all = text(list(&["--json"]));
    assert_eq!(text(list(&["--search", " \t\n ", "--json"])), all);
    assert_eq!(text(list(&["--json"])), all);
    for filters in [
        &["--kind", "kit", "--category", "pad"][..],
        &["--search", "pad missing"],
        &["--category", "bass", "--search", "pad verb"],
        &["--origin", "project", "--search", "pad verb"],
    ] {
        assert_eq!(
            data(list(&[filters, &["--json"]].concat())),
            json!({"patches":[]})
        );
        assert_eq!(text(list(filters)), "No matching sounds.\n");
    }
    for flag in ["--kind", "--origin"] {
        let result = list(&[flag, "bad"]);
        assert!(!result.status.success());
        let stderr = String::from_utf8(result.stderr).unwrap();
        assert!(stderr.contains(flag.trim_start_matches('-')), "{stderr}");
    }
}

#[test]
fn kit_catalog_lists_assigns_and_reopens_cross_kind_collisions() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("song.ffp"),
        include_bytes!("../../ff-core/tests/fixtures/kit-catalog.ffp"),
    )
    .unwrap();
    let run = |args: &[&str]| ff(dir, &[&["-p", "song.ffp"][..], args].concat());
    let list = |flags: &[&str]| data(run(&[&["patch", "list", "--json"][..], flags].concat()));
    let kits = list(&[
        "--kind",
        "kit",
        "--category",
        "drums",
        "--search",
        "PaDs percussion",
    ]);
    let rows = kits["patches"].as_array().unwrap();
    assert_eq!(rows.first().unwrap()["id"], "factory:drums");
    assert_eq!(rows.first().unwrap()["reference"], "factory:drums");
    assert_eq!(rows.last().unwrap()["id"], "init");
    assert_eq!(rows.last().unwrap()["origin"], "project");
    assert!(
        rows.iter()
            .all(|row| row["kind"] == "kit" && row["preview"] == "kit")
    );

    for _ in 0..3 {
        text(run(&["track", "add", "Sound"]));
    }
    for (name, expected) in [
        (
            "drums",
            [("factory:drums", "kit", "t1"), ("drums", "patch", "t2")],
        ),
        (
            "init",
            [("factory:init", "patch", "t3"), ("init", "kit", "t4")],
        ),
    ] {
        let listed = list(&["--search", name]);
        let rows: Vec<_> = listed["patches"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["name"] == name)
            .collect();
        assert_eq!(rows.len(), expected.len());
        for (row, (id, kind, track)) in rows.into_iter().zip(expected) {
            assert_eq!(row["id"], id);
            assert_eq!(row["kind"], kind);
            text(run(&["track", "patch", track, row["id"].as_str().unwrap()]));
        }
    }
    text(run(&["track", "add", "Audio", "--audio"]));
    for id in ["factory:drums", "init"] {
        let rejection = run(&["track", "patch", "t5", id]);
        assert!(!rejection.status.success());
        assert!(
            String::from_utf8(rejection.stderr)
                .unwrap()
                .contains("audio track")
        );
    }

    let check_assignments = |expected: &[&str]| {
        let state = data(run(&["state", "--json"]));
        let listed = list(&[]);
        let tracks = state["tracks"].as_array().unwrap();
        assert_eq!(tracks.len(), expected.len() + 1); // Includes the audio track.
        for (track, id) in tracks.iter().zip(expected) {
            assert_eq!(track["patch"], *id);
            let row = listed["patches"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"] == *id)
                .unwrap();
            assert_eq!(row["tracks"], json!([track["id"]]));
        }
    };
    check_assignments(&["factory:drums", "drums", "factory:init", "init"]);
    text(run(&["patch", "rename", "drums", "local-patch"]));
    text(run(&["kit", "rename", "init", "local-kit"]));
    check_assignments(&["factory:drums", "local-patch", "factory:init", "local-kit"]);
}

#[test]
fn colliding_ids_assign_exact_sounds_and_report_exclusive_track_usage() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let file = dir.join("song.ffp");
    fixture::save_empty(&file);
    let mut project: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    project["patches"] = json!([{ "name": "init", "blocks": [], "cables": [] }]);
    fs::write(&file, project.to_string()).unwrap();
    let run = |args: &[&str]| ff(dir, &[&["-p", "song.ffp"][..], args].concat());
    let results = || data(run(&["patch", "list", "--search", "INIT", "--json"]));
    let rows = results();
    let rows = rows["patches"].as_array().unwrap();
    let ids = rows
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(ids, ["factory:init", "init"]);
    assert_eq!(rows[1]["category"], Value::Null);
    assert_eq!(rows[1]["tags"], json!([]));

    text(run(&["track", "add", "Factory"]));
    text(run(&["track", "add", "Project", "--patch", ids[0]]));
    text(run(&["track", "add", "Audio", "--audio"]));
    text(run(&["track", "patch", "t1", ids[0]]));
    text(run(&["track", "patch", "t2", ids[1]]));
    for id in ids {
        let rejection = run(&["track", "patch", "t3", id]);
        assert!(!rejection.status.success());
        assert!(
            String::from_utf8(rejection.stderr)
                .unwrap()
                .contains("audio track")
        );
    }
    let rows = results();
    assert_eq!(rows["patches"][0]["tracks"], json!(["t1"]));
    assert_eq!(rows["patches"][1]["tracks"], json!(["t2"]));
    let project_only = data(run(&["patch", "list", "--origin", "project", "--json"]));
    assert_eq!(project_only, json!({"patches":[rows["patches"][1]]}));
    let table = text(run(&["patch", "list", "--search", "init"]));
    assert_eq!(
        table
            .lines()
            .map(|line| line.split_whitespace().collect::<Vec<_>>())
            .collect::<Vec<_>>(),
        [
            vec!["factory:init", "factory", "patch", "t1"],
            vec!["init", "project", "patch", "t2"],
        ]
    );
    let state = data(run(&["state", "--json"]));
    assert_eq!(state["tracks"][0]["patch"], "factory:init");
    assert_eq!(state["tracks"][1]["patch"], "init");
}
