//! Query overlapping frequency ranges on disk and in a live session.

use std::{f64::consts::TAU, path::Path, process::Output};

use serde_json::{Value, json};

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

fn reply(output: Output) -> Value {
    serde_json::from_slice(&success(output)).expect("JSON reply")
}

#[expect(clippy::cast_possible_truncation, reason = "WAV samples are f32")]
fn write_full_mix(file: &Path) {
    let mut wav = hound::WavWriter::create(
        file,
        hound::WavSpec {
            channels: 1,
            sample_rate: 8_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .expect("create WAV");
    let mut seed = 41_u32;
    let mut previous = 0.0_f64;
    for frame in 0..32_000 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let white = f64::from(seed) / 2.0_f64.powi(31) - 1.0;
        let highs = 0.12 * (white - previous);
        previous = white;
        let low = 0.008 * (TAU * f64::from(frame) * 65.4 / 8_000.0).sin();
        wav.write_sample((low + highs) as f32)
            .expect("write sample");
    }
    wav.finalize().expect("finish WAV");
}

fn song(root: &Path) {
    live::project::save_empty(&root.join("server/song.ffp"));
    write_full_mix(&root.join("server/full.wav"));
    for args in [
        &["audio", "import", "full.wav"][..],
        &["track", "add", "bass", "--patch", "factory:sub-bass"],
        &["note", "add", "t2", "C3", "0", "4"],
    ] {
        success(saved(root, args));
    }
}

#[test]
fn clash_suggests_an_eq_cut_and_reports_less_overlap_after_the_cut() {
    let temp = live::dirs();
    let root = temp.path();
    song(root);
    let args = ["clash", "t1", "t2", "--from", "0.5", "--to", "4", "--json"];
    let first = reply(saved(root, &args));
    assert_eq!(first["a"], json!({"scope":"track","track":"t1"}));
    assert_eq!(first["b"], json!({"scope":"track","track":"t2"}));
    assert_eq!(first["from"], 0.5);
    assert_eq!(first["to"], 4.0);
    let range = first["ranges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|range| {
            range["low_hz"].as_f64().unwrap() >= 40.0 && range["high_hz"].as_f64().unwrap() <= 200.0
        })
        .unwrap_or_else(|| panic!("no bass clash in {first}"));
    assert!((0.1..=12.0).contains(&range["q"].as_f64().unwrap()));
    let text = success(saved(root, &args[..args.len() - 1]));
    let text = String::from_utf8(text).unwrap();
    assert!(
        text.lines().any(|line| {
            line.contains(" Hz  centre ")
                && line.contains(" Hz  Q ")
                && line.contains("  overlap ")
                && line.contains("%  t1 ")
                && line.contains(" dBFS  t2 ")
                && line.ends_with(" dBFS  louder t2")
        }),
        "{text}"
    );
    let (low, high) = (
        range["low_hz"].as_f64().unwrap(),
        range["high_hz"].as_f64().unwrap(),
    );
    let overlap = |report: &Value| {
        let bands = report["bands"].as_array().expect("31 band readings");
        assert_eq!(bands.len(), 31);
        let inside: Vec<_> = bands
            .iter()
            .filter(|band| (low..high).contains(&band["hz"].as_f64().expect("band centre")))
            .collect();
        inside
            .iter()
            .map(|band| band["overlap"].as_f64().expect("band overlap"))
            .sum::<f64>()
            / inside.len() as f64
    };
    success(saved(root, &["track", "insert", "add", "t1", "eq"]));
    success(saved(
        root,
        &[
            "track",
            "insert",
            "eq",
            "t1",
            "i1",
            "1",
            "--shape",
            "low_shelf",
            "--frequency-hz",
            &high.to_string(),
            "--gain-db",
            "-24",
        ],
    ));
    let after = reply(saved(root, &args));
    assert!(overlap(&after) < overlap(&first), "{range}\n{after}");

    let _session = live::Live::start(root);
    success(live::run(root, &["open", "../server/song.ffp"]));
    assert_eq!(reply(live::run(root, &args)), after);
}

#[test]
fn rest_excludes_the_named_track_and_its_sends_and_clears_solos() {
    let temp = live::dirs();
    let root = temp.path();
    song(root);
    let read = || reply(saved(root, &["clash", "t1", "--json"]));
    let baseline = read();
    assert_eq!(baseline["b"], json!({"scope":"rest","track":"t1"}));
    assert_eq!(baseline["to"], 8.0);
    assert_ne!(baseline["ranges"], json!([]));
    let after_bass = reply(saved(
        root,
        &["clash", "t1", "--from", "6", "--to", "8", "--json"],
    ));
    assert_eq!(after_bass["ranges"], json!([]));
    for args in [
        &["master", "volume", "-50"][..],
        &["master", "limiter", "on", "--gain-db", "18"],
        &["track", "solo", "t1", "on"],
        &["track", "solo", "t2", "on"],
        &["return", "add", "room", "--effect", "reverb"],
        &["send", "set", "t1", "r1", "0"],
    ] {
        success(saved(root, args));
    }
    assert_eq!(read(), baseline);
    success(saved(root, &["send", "set", "t2", "r1", "0"]));
    assert_ne!(
        read()["bands"],
        baseline["bands"],
        "the other track's return should be heard"
    );
    success(saved(root, &["track", "mute", "t2", "on"]));
    let muted = read();
    assert_eq!(muted["ranges"], json!([]));
    assert_eq!(success(saved(root, &["clash", "t1"])), b"No clashes\n");
    assert!(muted["bands"].as_array().unwrap().iter().all(|band| {
        band["overlap"] == 0.0 && band["a_db"].is_null() && band["b_db"].is_null()
    }));
    let isolated = reply(saved(root, &["clash", "t1", "t2", "--json"]));
    assert_ne!(isolated["ranges"], json!([]));
}

#[test]
fn rejects_same_track_unknown_tracks_and_invalid_ranges() {
    let temp = live::dirs();
    let root = temp.path();
    song(root);
    for (args, code) in [
        (&["clash", "t1", "t1", "--json"][..], "invalid_argument"),
        (&["clash", "t1", "t99", "--json"], "unknown_track"),
        (&["clash", "t99", "--json"], "unknown_track"),
        (
            &["clash", "t1", "--from", "4", "--to", "2", "--json"],
            "invalid_range",
        ),
    ] {
        let out = saved(root, args);
        assert_eq!(out.status.code(), Some(1));
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["error"]["code"], code, "{error}");
    }
}
