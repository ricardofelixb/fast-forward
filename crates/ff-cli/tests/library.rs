//! Search the catalog and use the IDs returned by the CLI.
#![forbid(unsafe_code)]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::{Value, json};

#[path = "support/project.rs"]
mod fixture;

fn ff(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ff"))
        .current_dir(dir)
        .env("XDG_RUNTIME_DIR", dir)
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir)
        .args(args)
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
