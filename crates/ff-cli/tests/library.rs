//! Search the catalog and use the IDs returned by the CLI.
#![forbid(unsafe_code)]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::{Value, json};

fn ff(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ff"))
        .current_dir(dir)
        .env("XDG_RUNTIME_DIR", dir)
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
        " \tWaRm  vErB ",
    ];
    assert_eq!(
        data(list(&[&filters[..], &["--json"]].concat())),
        json!({"patches":[{
            "name":"warm-pad", "factory":true, "tracks":[], "id":"factory:warm-pad",
            "origin":"factory", "kind":"patch", "category":"pad", "tags":["triangle","reverb"],
            "preview":"melodic", "reference":"warm-pad", "kits":[]
        }]})
    );
    assert_eq!(
        text(list(&filters)),
        "factory:warm-pad  factory  patch  unused\n"
    );

    let all = text(list(&["--json"]));
    assert_eq!(text(list(&["--search", " \t\n ", "--json"])), all);
    assert_eq!(text(list(&["--json"])), all);
    for filters in [
        &["--kind", "kit"][..],
        &["--search", "warm missing"],
        &["--category", "bass", "--search", "warm verb"],
        &["--origin", "project", "--search", "warm verb"],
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
fn list_excludes_kits_even_when_the_project_contains_one() {
    let temp = tempfile::tempdir().unwrap();
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/shot/sound-shadow.ffp"
    );
    let list = |filters: &[&str]| {
        data(ff(
            temp.path(),
            &[&["-p", fixture, "patch", "list", "--json"][..], filters].concat(),
        ))
    };
    assert_eq!(list(&["--kind", "kit"]), json!({"patches":[]}));
    let rows = list(&["--origin", "project"]);
    let ids = rows["patches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(ids, ["init"]);
}

#[test]
fn colliding_ids_assign_exact_sounds_and_report_exclusive_track_usage() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    text(ff(dir, &["project", "new", "song.ffp"]));
    let file = dir.join("song.ffp");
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
