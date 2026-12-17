//! Sweep a built-in EQ on a saved audio track.
#![forbid(unsafe_code)]

use std::{f64::consts::TAU, path::Path, process::Command};

use insta_cmd::assert_cmd_snapshot;
use serde_json::{Value, json};

#[path = "support/project.rs"]
mod project;

fn ff(dir: &Path, args: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ff"));
    command
        .current_dir(dir)
        .args(["-p", "song.ffp"])
        .args(args.split_whitespace());
    command
}

fn run(dir: &Path, args: &str) -> Vec<u8> {
    let output = ff(dir, args).output().expect("ff starts");
    assert!(
        output.status.success(),
        "{args}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[expect(clippy::cast_possible_truncation, reason = "WAV samples are f32")]
fn write_full_mix(path: &Path) {
    let mut wav = hound::WavWriter::create(
        path,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .expect("create WAV");
    let mut seed = 41_u32;
    for frame in 0..48_000 * 9 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let white = f64::from(seed) / 2.0_f64.powi(31) - 1.0;
        let low = (TAU * f64::from(frame) * 80.0 / 48_000.0).sin();
        wav.write_sample((0.12 * (white + low)) as f32)
            .expect("write sample");
    }
    wav.finalize().expect("finish WAV");
}

#[test]
fn measure_hears_a_high_pass_sweep_on_an_audio_track() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    project::save_empty(&dir.join("song.ffp"));
    write_full_mix(&dir.join("full.wav"));
    for args in [
        "audio import full.wav",
        "track insert add t1 eq",
        "track insert eq t1 i1 1 --shape high_pass --frequency-hz 40",
        "automation set t1 i1.band1.frequency 0 40",
        "automation set t1 i1.band1.frequency 16 2000",
    ] {
        run(dir, args);
    }
    let query = |args| -> Value {
        serde_json::from_slice(&run(dir, &format!("{args} --json"))).expect("JSON reply")
    };
    let low = |args| query(args)["low_db"].as_f64().expect("low-band energy");
    let drop =
        low("measure --track t1 --from 0 --to 1") - low("measure --track t1 --from 15 --to 16");
    assert!(drop >= 15.0, "low band fell by only {drop} dB");

    let targets = query("automation targets t1");
    let targets = targets["targets"].as_array().unwrap();
    // Volume, band 1 frequency (no gain on a high pass), frequency and gain on
    // bands 2-8, Q on the six peaking bands, then pan.
    assert_eq!(targets.len(), 23);
    assert_eq!(targets[22]["target"], "pan");
    assert_eq!(
        targets[1],
        json!({"target": "i1.band1.frequency", "unit": "Hz", "min": 20.0, "max": 20_000.0,
               "scale": "exponential", "base": 40.0, "stepped": false, "automated": true})
    );
    assert_eq!(targets[2]["target"], "i1.band2.frequency");
    assert_eq!(targets[3]["target"], "i1.band2.gain");
    assert_eq!(targets[3]["unit"], "dB");
    assert_eq!(targets[4]["target"], "i1.band2.q");

    let lane = || {
        query("automation list t1 --target i1.band1.frequency --at 16")["tracks"][0]["lanes"][0]
            .clone()
    };
    let active = lane();
    assert_eq!(active["status"], "active");
    assert_eq!(active["unit"], "Hz");
    assert_eq!(active["value"], 2000.0);
    assert_cmd_snapshot!(
        "eq_list_at",
        ff(
            dir,
            "automation list t1 --target i1.band1.frequency --at 16"
        )
    );
    run(dir, "track insert remove t1 i1");
    let unresolved = lane();
    assert_eq!(unresolved["status"], "unresolved");
    assert_eq!(unresolved["points"], active["points"]);
}
