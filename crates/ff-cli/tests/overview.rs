//! Section analysis through the saved-project and live command paths.

use std::{path::Path, process::Output};

use serde_json::{Value, json};

#[path = "support/live.rs"]
mod live;

fn saved(root: &Path, args: &[&str]) -> Vec<u8> {
    checked(
        live::ff(root, "server", &[&["-p", "song.ffp"], args].concat())
            .output()
            .expect("ff starts"),
    )
}

fn checked(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn edit(root: &Path, line: &str) {
    saved(root, &line.split_whitespace().collect::<Vec<_>>());
}

fn query(root: &Path, args: &[&str]) -> Value {
    serde_json::from_slice(&saved(root, args)).expect("JSON reply")
}

fn overview(root: &Path, options: &[&str]) -> Value {
    query(root, &[&["overview", "--json"], options].concat())
}

fn track_ids(section: &Value) -> Vec<&str> {
    let mut ids: Vec<_> = section["tracks"]
        .as_array()
        .expect("section tracks")
        .iter()
        .map(|track| track["id"].as_str().expect("track ID"))
        .collect();
    ids.sort_unstable();
    ids
}

#[test]
fn overview_finds_sections_and_lists_playing_tracks_and_automation() {
    let temp = live::dirs();
    let root = temp.path();
    live::project::save_empty(&root.join("server/song.ffp"));
    for line in [
        // Converting 96 beats to seconds and back at 179 BPM rounds above the bar end.
        "tempo set 179",
        "track add Drums --patch factory:drums",
        "track add Bass --patch factory:sub-bass",
        "track add Pad",
        "track add Fill",
        "track add Muted",
        "track mute t5 on",
        "note add t5 C4 0 96",
        "automation set t5 volume 40 -6",
        "automation set t3 volume 64 -60",
        // Rise above the activity threshold within the pad's first bar.
        "automation set t3 volume 65 -24",
        "automation set t3 volume 96 0",
        // The last bar of the intro is a fill, not a section of its own.
        "note add t4 C4 28 3.5",
    ] {
        edit(root, line);
    }
    for bar in 0..24 {
        let beat = bar * 4;
        if !(8..16).contains(&bar) {
            for hit in [beat, beat + 1, beat + 2, beat + 3] {
                edit(root, &format!("note add t1 42 {hit} 0.5 --vel 127"));
            }
        }
        if bar >= 8 {
            edit(root, &format!("note add t2 C2 {beat} 4"));
        }
        if bar >= 16 {
            for pitch in ["C5", "E5", "G5"] {
                edit(root, &format!("note add t3 {pitch} {beat} 3.5 --vel 127"));
            }
        }
    }

    let report = overview(root, &[]);
    assert_eq!(report["muted"], json!(["t5"]));
    assert_eq!(report["from"], 0.0);
    assert_eq!(report["to"], 96.0);
    assert_eq!(report["bars"], 24);
    let sections = report["sections"].as_array().unwrap();
    assert_eq!(sections.len(), 3, "{report:#}");
    for (i, (tracks, entering, leaving)) in [
        (&["t1"][..], &["t1"][..], &[][..]),
        (&["t2"][..], &["t2"][..], &["t1"][..]),
        (&["t1", "t2", "t3"][..], &["t1", "t3"][..], &[][..]),
    ]
    .into_iter()
    .enumerate()
    {
        let section = &sections[i];
        assert_eq!(section["start"], i as f64 * 32.0);
        assert_eq!(section["end"], (i + 1) as f64 * 32.0);
        assert_eq!(section["bars"], 8);
        assert_eq!(track_ids(section), tracks);
        assert_eq!(section["entering"], json!(entering));
        assert_eq!(section["leaving"], json!(leaving));
    }
    assert_eq!(sections[0]["reasons"], json!(["start"]));
    for section in &sections[1..] {
        assert!(
            section["reasons"]
                .as_array()
                .unwrap()
                .contains(&json!("tracks"))
        );
    }
    assert!(
        sections[1]["reasons"]
            .as_array()
            .unwrap()
            .contains(&json!("low_end"))
    );
    assert_eq!(sections[1]["automation"], json!([]));
    assert_eq!(sections[2]["automation"][0]["track"], "t3");
    assert_eq!(sections[2]["automation"][0]["target"], "volume");
    assert_eq!(sections[2]["automation"][0]["points"], 2);
    assert_eq!(sections[2]["automation"][0]["from_value"], -60.0);
    assert_eq!(sections[2]["automation"][0]["to_value"], 0.0);
    assert_eq!(sections[2]["automation"][0]["enabled"], true);

    let middle = overview(root, &["--from", "32", "--to", "64"]);
    assert_eq!(middle["sections"].as_array().unwrap().len(), 1);
    let text = String::from_utf8(saved(root, &["overview"])).unwrap();
    let headers: Vec<_> = text
        .lines()
        .filter(|line| line.starts_with("bars "))
        .collect();
    assert_eq!(headers.len(), 3);
    assert!(headers[1].starts_with("bars 9–16 (beats 32–64)  tracks"));
    assert!(text.contains("  t2 Bass "));
    assert!(text.contains("  automation t3 volume -60 → 0"));

    let _live = live::Live::start(root);
    checked(live::run(root, &["open", "../server/song.ffp"]));
    let result: Value =
        serde_json::from_slice(&checked(live::run(root, &["overview", "--json"]))).unwrap();
    assert_eq!(result, report);
}

#[test]
fn a_level_jump_splits_the_same_active_track_and_uses_the_shared_low_bands() {
    let temp = live::dirs();
    let root = temp.path();
    live::project::save_empty(&root.join("server/song.ffp"));
    for line in [
        "track add Bass --patch factory:sub-bass",
        "track add Lead",
        "track solo t1 on",
        "track mute t1 on", // Solo overrides mute in the mix.
        "note add t2 C5 0 16",
        "master limiter off",
        "master volume -3",
        "automation set t1 volume 7.999 -6",
        "automation set t1 volume 8 0",
    ] {
        edit(root, line);
    }
    for beat in [0, 4, 8, 12] {
        edit(root, &format!("note add t1 C2 {beat} 4"));
    }
    let result = overview(root, &["--from", "2", "--to", "15"]);
    assert_eq!(result["bars"], 4);
    assert_eq!(result["muted"], json!(["t2"]));
    let [first, second] = result["sections"].as_array().unwrap().as_slice() else {
        panic!("expected two sections: {result:#}");
    };
    assert_eq!(first["start"], 2.0);
    assert_eq!(first["end"], 8.0);
    assert_eq!(second["start"], 8.0);
    assert_eq!(second["end"], 15.0);
    assert_eq!(second["reasons"], json!(["level"]));
    assert_eq!(track_ids(first), ["t1"]);
    assert_eq!(track_ids(second), ["t1"]);
    let level = |section: &Value| section["mix"]["rms_dbfs"].as_f64().expect("mix RMS");
    let jump = level(second) - level(first);
    assert!((jump - 6.0).abs() < 0.2, "found {jump} dB");

    let measure = query(
        root,
        &[
            "measure", "--from", "8", "--to", "15", "--tail", "0", "--json",
        ],
    );
    for field in ["rms_dbfs", "peak_dbfs"] {
        let difference = second["mix"][field].as_f64().unwrap() - measure[field].as_f64().unwrap();
        assert!(difference.abs() < 0.001, "{field}: {difference} dB");
    }
    let spectrum = query(
        root,
        &[
            "spectrum", "--from", "8", "--to", "15", "--tail", "0", "--json",
        ],
    );
    let low_power: f64 = spectrum["bands"].as_array().unwrap()[..7]
        .iter()
        .filter_map(|band| band["relative_db"].as_f64())
        .map(|db| 10.0_f64.powf(db / 10.0))
        .sum();
    let low = second["mix"]["low_db"].as_f64().unwrap();
    assert!(
        (low - 10.0 * low_power.log10()).abs() < 0.05,
        "found {low} dB"
    );

    let result = overview(root, &["--from", "4", "--to", "15"]);
    let [section] = result["sections"].as_array().unwrap().as_slice() else {
        panic!("the one-bar opening should merge forward: {result:#}");
    };
    assert_eq!(section["start"], 4.0);
    assert_eq!(section["end"], 15.0);
    assert_eq!(section["reasons"], json!(["start"]));
}

#[test]
fn sections_list_lanes_on_audible_returns_and_the_master() {
    let temp = live::dirs();
    let root = temp.path();
    live::project::save_empty(&root.join("server/song.ffp"));
    for line in [
        "track add Lead",
        "note add t1 C4 0 8",
        "track add Quiet",
        "track mute t2 on",
        "automation set t2 volume 0 -6",
        "automation set t2 volume 4 0",
        "return add Echo --effect delay",
        "send set t1 r1 0",
        "return add Off",
        "return mute r2 on",
        "automation set r1 volume 0 -12",
        "automation set r1 volume 4 0",
        "automation set r2 volume 0 -12",
        "automation set r2 volume 4 0",
        "automation set master volume 0 0",
        "automation set master volume 4 -6",
    ] {
        edit(root, line);
    }

    let report = overview(root, &["--from", "0", "--to", "8"]);
    let sections = report["sections"].as_array().unwrap();
    assert_eq!(sections.len(), 1, "{report:#}");
    assert_eq!(
        sections[0]["automation"],
        json!([
            {"track": "r1", "target": "volume", "points": 2,
             "from_value": -12.0, "to_value": 0.0, "enabled": true},
            {"track": "master", "target": "volume", "points": 2,
             "from_value": 0.0, "to_value": -6.0, "enabled": true},
        ])
    );
    let text = String::from_utf8(saved(root, &["overview", "--from", "0", "--to", "8"])).unwrap();
    assert!(text.contains("  automation r1 volume -12 → 0\n"), "{text}");
    assert!(
        text.contains("  automation master volume 0 → -6\n"),
        "{text}"
    );
    assert!(!text.contains("automation t2"), "{text}");
    assert!(!text.contains("automation r2"), "{text}");
}
