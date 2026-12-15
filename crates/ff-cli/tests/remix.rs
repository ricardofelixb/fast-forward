//! Re-mix a printed groove and an added bass using only the CLI's readings and edits.
#![forbid(unsafe_code)]

use std::{path::Path, process::Command};

use ff_dsp::{ClashRange, ClashReading, Measurement, SpectrumReading};
use serde::de::DeserializeOwned;
use serde_json::Value;

#[path = "support/project.rs"]
mod project;
#[path = "support/live/server.rs"]
mod server;

const MIX_MEASURE: &str = "measure --from 0 --to 64 --tail 0";
const INTRO_SPECTRUM: &str = "spectrum --track t1 --from 0 --to 15";

fn ff(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
    command.current_dir(dir).env("XDG_RUNTIME_DIR", dir);
    command
}

fn checked(command: &mut Command) -> Vec<u8> {
    let output = command.output().expect("ff starts");
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

struct Saved<'a> {
    dir: &'a Path,
    file: &'static str,
}

impl Saved<'_> {
    fn command(&self, args: &str) -> Command {
        let mut command = ff(self.dir);
        command
            .args(["-p", self.file])
            .args(args.split_whitespace());
        command
    }

    fn edit(&self, args: &str) {
        checked(&mut self.command(args));
    }

    fn read<T: DeserializeOwned>(&self, args: &str) -> T {
        let stdout = checked(self.command(args).arg("--json"));
        serde_json::from_slice(&stdout).expect("JSON reply")
    }
}

fn build_song(dir: &Path) -> Saved<'_> {
    let groove = Saved {
        dir,
        file: "groove.ffp",
    };
    // Unlike `project new`, the empty fixture reserves no starter track IDs.
    project::save_empty(&dir.join(groove.file));
    for edit in [
        "tempo set 124",
        "track add Drums --patch factory:drums",
        "track add Bass --patch factory:bass",
        "clip add t1 0 4",
        "clip add t2 0 4",
        "note add t1 39 1 0.25",
        "note add t1 39 3 0.25",
        "note add t1 46 3.75 0.25 --vel 110",
    ] {
        groove.edit(edit);
    }
    for beat in 0..4 {
        groove.edit(&format!("note add t1 36 {beat} 0.25 --vel 65"));
        groove.edit(&format!("note add t1 42 {beat}.5 0.125"));
        groove.edit(&format!("note add t2 E1 {beat} 0.75 --vel 75"));
    }
    for edit in [
        "clip loop c1 16",
        "clip loop c2 16",
        "render fullmix.wav --to 64 --tail 0",
    ] {
        groove.edit(edit);
    }

    let song = Saved {
        dir,
        file: "song.ffp",
    };
    project::save_empty(&dir.join(song.file));
    for edit in [
        "tempo set 124",
        "audio import fullmix.wav --start 0",
        "track add Bass --patch factory:sub-bass",
        "clip add t2 16 4",
        // An octave-up pickup into beat four, repeated from the fifth bar.
        "note add t2 E2 18.75 0.75",
        "clip loop c2 12",
        "return add Echo --effect delay",
    ] {
        song.edit(edit);
    }
    song
}

fn carve(song: &Saved<'_>, entry: f64, first: &ClashRange, second: Option<&ClashRange>) {
    let cutoff = first.high_hz.round();
    song.edit("track insert add t1 eq");
    song.edit(&format!(
        "track insert eq t1 i1 1 --shape high_pass --slope 24 --frequency-hz {cutoff}"
    ));
    for (beat, hz) in [(0.0, 20.0), (15.75, 20.0), (entry, first.high_hz)] {
        song.edit(&format!("automation set t1 i1.band1.frequency {beat} {hz}"));
    }
    if let Some(range) = second {
        song.edit(&format!(
            "track insert eq t1 i1 3 --shape peak --frequency-hz {} --q {} --gain-db -4",
            range.centre_hz, range.q
        ));
    }
}

fn assert_less_clash(before: &ClashReading, after: &ClashReading, range: &ClashRange) {
    let in_range = |hz| (range.low_hz..range.high_hz).contains(&hz);
    let mut count = 0;
    let mut overlap_drop = 0.0;
    let mut measured_low_band = false;
    assert_eq!(before.bands.len(), after.bands.len());
    for (old, new) in before.bands.iter().zip(&after.bands) {
        assert_eq!(old.hz.to_bits(), new.hz.to_bits(), "band centres changed");
        if in_range(old.hz) {
            count += 1;
            overlap_drop += old.overlap - new.overlap;
        }
        // A band close to the cutoff does not get the full 24 dB attenuation.
        if old.hz <= range.high_hz / 2.0 {
            measured_low_band |= old.a_db.is_some();
            if let Some(new_db) = new.a_db {
                let old_db = old.a_db.expect("no new clash below the cutoff octave");
                assert!(
                    old_db - new_db >= 12.0,
                    "{} Hz: {old_db} → {new_db} dBFS",
                    old.hz
                );
            }
        }
    }
    assert!(count > 0, "no band centres inside {range:?}");
    assert!(
        measured_low_band,
        "fixture has no measured clash an octave below {range:?}"
    );
    let drop = overlap_drop / f64::from(count);
    let gone = !after
        .ranges
        .iter()
        .any(|new| new.low_hz < range.high_hz && new.high_hz > range.low_hz);
    assert!(
        gone || drop >= 0.3,
        "overlap fell only {drop} in {range:?}; remaining ranges: {:?}",
        after.ranges
    );
}

fn assert_intro_unchanged(before: &SpectrumReading, after: &SpectrumReading) {
    assert_eq!(before.bands.len(), after.bands.len());
    for (old, new) in before
        .bands
        .iter()
        .zip(&after.bands)
        .filter(|(old, _)| old.hz >= 40.0)
    {
        assert_eq!(old.hz.to_bits(), new.hz.to_bits(), "band centres changed");
        match (old.level_db, new.level_db) {
            (Some(old_db), Some(new_db)) => assert!(
                (old_db - new_db).abs() <= 1.0,
                "intro at {} Hz: {old_db} → {new_db} dBFS",
                old.hz
            ),
            (old_db, new_db) => assert_eq!(old_db, new_db, "intro at {} Hz", old.hz),
        }
    }
}

fn assert_throw_and_fade(song: &Saved<'_>, entry: f64) {
    let rms = |scope: &str, from| {
        let to = from + 1;
        song.read::<Measurement>(&format!("measure {scope} --from {from} --to {to} --tail 0"))
            .rms_dbfs
            .expect("audible RMS")
    };
    let throw = rms("--return r1", 15) - rms("--return r1", 11);
    assert!(throw >= 20.0, "echo throw rose only {throw} dB");
    let fade = rms("--track t1", 59) - rms("--track t1", 63);
    assert!(fade >= 10.0, "last beat faded only {fade} dB");

    let overview: Value = song.read("overview");
    let sections = overview["sections"].as_array().expect("sections");
    for start in [0.0, entry] {
        let section = sections
            .iter()
            .find(|section| section["start"] == start)
            .expect("section with automation");
        let lanes = section["automation"].as_array().expect("automation lanes");
        for target in ["i1.band1.frequency", "send.r1"] {
            assert!(
                lanes.iter().any(|lane| lane["target"] == target
                    && lane["track"] == "t1"
                    && lane["enabled"] == true),
                "section at {start} lacks the {target} lane: {section}"
            );
        }
    }
}

fn assert_levels_unchanged(song: &Saved<'_>, baseline_mixer: &Value, baseline: &Measurement) {
    let mixer: Value = song.read("mixer");
    assert_eq!(baseline_mixer["master"]["volume_db"], 0.0);
    assert_eq!(baseline_mixer["master"]["limiter"], true);
    for key in ["volume_db", "limiter"] {
        assert_eq!(
            mixer["master"][key], baseline_mixer["master"][key],
            "master {key}"
        );
    }
    for (i, track) in ["t1", "t2"].into_iter().enumerate() {
        assert_eq!(baseline_mixer["tracks"][i]["id"], track);
        assert_eq!(mixer["tracks"][i]["id"], track);
        assert_eq!(
            mixer["tracks"][i]["volume_db"], baseline_mixer["tracks"][i]["volume_db"],
            "{track} volume"
        );
        let automation: Value = song.read(&format!("automation list {track}"));
        assert_eq!(automation["tracks"][0]["id"], track);
        assert!(
            automation["tracks"][0]["lanes"]
                .as_array()
                .expect("track lanes")
                .iter()
                .all(|lane| lane["target"] != "volume")
        );
    }
    let final_mix: Measurement = song.read(MIX_MEASURE);
    assert_eq!(final_mix.clipped_samples, 0);
    let loss = baseline.lufs.expect("baseline LUFS") - final_mix.lufs.expect("final LUFS");
    assert!(loss <= 3.0, "the mix lost {loss} LU");
}

#[test]
fn remix_a_bass_clash_without_turning_down_the_mix() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let song = build_song(dir);
    let baseline_mixer = song.read("mixer");
    let baseline_mix = song.read(MIX_MEASURE);

    let overview: Value = song.read("overview");
    let entry = overview["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|section| {
            section["entering"]
                .as_array()
                .unwrap()
                .iter()
                .any(|id| id == "t2")
        })
        .expect("overview finds the bass entry");
    assert_eq!(entry["start"], 16.0);
    assert!(
        entry["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason == "tracks")
    );
    let entry = entry["start"].as_f64().unwrap();
    let clash_args = format!("clash t1 t2 --from {entry} --to 64");
    let before: ClashReading = song.read(&clash_args);
    let mut ranges: Vec<_> = before
        .ranges
        .iter()
        .filter(|range| range.low_hz < 500.0)
        .collect();
    ranges.sort_by(|a, b| a.low_hz.total_cmp(&b.low_hz));
    let range = ranges
        .first()
        .filter(|range| range.low_hz < 200.0)
        .expect("low-end clash");
    let intro: SpectrumReading = song.read(INTRO_SPECTRUM);

    carve(&song, entry, range, ranges.get(1).copied());
    for (beat, db) in [
        (0.0, -60),
        (14.75, -60),
        (15.0, -6),
        (15.75, -6),
        (entry, -60),
    ] {
        song.edit(&format!("automation set t1 send.r1 {beat} {db}"));
    }
    song.edit("audio fade c1 --out 4");

    let after: Value = song.read(&clash_args);
    let reading = serde_json::from_value(after.clone()).unwrap();
    assert_less_clash(&before, &reading, range);
    assert_intro_unchanged(&intro, &song.read(INTRO_SPECTRUM));
    assert_throw_and_fade(&song, entry);
    assert_levels_unchanged(&song, &baseline_mixer, &baseline_mix);

    let mut command = ff(dir);
    command.args(["serve", song.file, "--no-audio", "--no-midi"]);
    let mut live = server::Live::spawn(command, dir);
    let result: Value = serde_json::from_slice(&checked(
        ff(dir).args(clash_args.split_whitespace()).arg("--json"),
    ))
    .unwrap();
    assert_eq!(result, after);
    checked(ff(dir).arg("quit"));
    assert!(live.0.wait().unwrap().success());
}
