//! Read spectrum bands through the disk and live query paths.

use std::{path::Path, process::Output};

use serde_json::Value;

#[path = "support/live.rs"]
mod live;

fn saved(root: &Path, args: &[&str]) -> Output {
    live::ff(root, "server", &[&["-p", "song.ffp"], args].concat())
        .output()
        .expect("ff starts")
}

fn success(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn json(output: Output) -> Value {
    serde_json::from_slice(&success(output)).expect("JSON reply")
}

#[test]
fn track_peaks_and_live_mix_match_the_saved_song() {
    let temp = live::dirs();
    let root = temp.path();
    live::project::save_empty(&root.join("server/song.ffp"));
    for edit in [
        "track add bass",
        "note add t1 C2 0 4",
        "track add lead",
        "note add t2 C7 0 4",
        "track add drums --patch factory:drums",
        "note add t3 36 1 1",
        "return add room --effect reverb",
        "send set t1 r1 -6",
    ] {
        success(saved(root, &edit.split_whitespace().collect::<Vec<_>>()));
    }
    for (id, limit) in [("t1", 200.0), ("t2", 1_000.0)] {
        let report = json(saved(root, &["spectrum", "--track", id, "--json"]));
        assert_eq!(report["scope"], id);
        let bands = report["bands"].as_array().unwrap();
        assert_eq!(bands.len(), 31);
        let peak = bands
            .iter()
            .filter_map(|band| Some((band["level_db"].as_f64()?, band["hz"].as_f64()?)))
            .max_by(|(a, _), (b, _)| a.total_cmp(b))
            .unwrap()
            .1;
        if id == "t1" {
            assert!(peak < limit, "bass peaked at {peak} Hz");
        } else {
            assert!(peak > limit, "lead peaked at {peak} Hz");
        }
    }
    let text = String::from_utf8(success(saved(root, &["spectrum", "--track", "t1"]))).unwrap();
    assert_eq!(text.lines().count(), 31);
    assert!(
        text.lines()
            .any(|line| line.contains("Hz") && line.contains("dBFS") && line.ends_with(" dB"))
    );

    let _live = live::Live::start(root);
    success(live::run(root, &["open", "../server/song.ffp"]));
    for (args, scope) in [
        (&["spectrum", "--json"][..], "mix"),
        (
            &["spectrum", "--track", "t3", "--pad", "36", "--json"][..],
            "t3 pad 36 (Kick)",
        ),
        (
            &[
                "spectrum", "--return", "r1", "--from", "1", "--to", "2", "--tail", "0.1", "--json",
            ][..],
            "r1",
        ),
    ] {
        let report = json(saved(root, args));
        assert_eq!(report["scope"], scope);
        assert_eq!(report["silent"], false);
        assert_eq!(json(live::run(root, args)), report);
    }
}

#[test]
fn scope_errors_match_measure_and_empty_bands_print_dashes() {
    let temp = live::dirs();
    let root = temp.path();
    live::project::save_empty(&root.join("server/song.ffp"));
    for args in [&["--pad", "36"][..], &["--track", "t1", "--return", "r1"]] {
        let error = |name| {
            let out = saved(root, &[&[name, "--json"], args].concat());
            assert_eq!(out.status.code(), Some(1));
            serde_json::from_slice::<Value>(&out.stderr).expect("JSON error")
        };
        assert_eq!(error("spectrum")["error"]["code"], "cli_error");
        assert_eq!(error("spectrum"), error("measure"));
    }
    let text = String::from_utf8(success(saved(root, &["spectrum"]))).unwrap();
    assert_eq!(text.lines().count(), 31);
    assert!(text.lines().all(|line| line.ends_with("Hz  -  -")));
}
