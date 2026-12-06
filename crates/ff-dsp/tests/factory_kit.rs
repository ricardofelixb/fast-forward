//! Factory patches must be available without embedding project copies and sound distinct.
use std::f64::consts::TAU;

use ff_core::Project;
use ff_dsp::{SAMPLE_RATE, render};
use serde_json::json;

fn play(patch: &str, pitches: &[u8]) -> Vec<f32> {
    let notes: Vec<_> = pitches.iter().enumerate().map(|(i, pitch)| {
        json!({"id":format!("n{}", i + 1),"pitch":pitch,"start":0,"length":4,"vel":100})
    }).collect();
    let mut data = serde_json::to_value(Project::new("Factory")).expect("project serializes");
    data["tracks"] = json!([{"id":"t1","name":"Factory","kind":"notes","patch":patch,"volume_db":0,
        "muted":false,"pan":0.0,"soloed":false,"sends":[],"automation":[],"clips":[{"id":"c1","start":0,"length":4,"loops":1,"audio":null,"notes":notes}]}]);
    data["next_id"] = json!({"track":2,"clip":2,"note":pitches.len() + 1,"return":1});
    let project: Project = serde_json::from_value(data).expect("factory patch resolves on load");
    assert!(
        project
            .patch(patch)
            .expect("the named factory patch is embedded")
            .reaches_output()
    );
    render(&project, Some(0.0)).into_iter().step_by(2).collect()
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().map(|x| x.abs()).fold(0.0, f32::max)
}

fn centroid(samples: &[f32]) -> f64 {
    let window: Vec<_> = samples
        .iter()
        .enumerate()
        .map(|(i, x)| f64::from(*x) * (0.5 - 0.5 * (TAU * i as f64 / samples.len() as f64).cos()))
        .collect();
    let (mut total, mut weighted) = (0.0, 0.0);
    for k in 0..=window.len() / 2 {
        let phase = TAU * k as f64 / window.len() as f64;
        let (re, im) = window
            .iter()
            .enumerate()
            .fold((0.0, 0.0), |(re, im), (i, x)| {
                let (s, c) = (phase * i as f64).sin_cos();
                (re + x * c, im + x * s)
            });
        let magnitude = re.hypot(im);
        total += magnitude;
        weighted += k as f64 * magnitude;
    }
    weighted / total * f64::from(SAMPLE_RATE) / samples.len() as f64
}

#[test]
fn each_factory_patch_has_a_usable_level_and_distinct_spectrum() {
    let mut centroids = [0.0; 6];
    for (i, name) in ["init", "warm-pad", "sub-bass", "pluck", "lead", "keys"]
        .into_iter()
        .enumerate()
    {
        let audio = play(name, &[60, 64, 67]);
        let dbfs = 20.0 * peak(&audio).log10();
        assert!((-18.0..=-3.0).contains(&dbfs), "{name}: {dbfs} dBFS");
        centroids[i] = centroid(&audio[4_800..6_848]);
    }
    for i in [0, 1, 3, 5] {
        assert!(
            centroids[2] < centroids[i] && centroids[i] < centroids[4],
            "{centroids:?}"
        );
    }
}

#[test]
fn pad_swells_slower_than_pluck_and_pluck_decays_on_a_held_note() {
    let pad = play("warm-pad", &[60]);
    let pluck = play("pluck", &[60]);
    let reach = |samples: &[f32]| {
        let target = peak(samples) * 0.9;
        samples
            .iter()
            .position(|x| x.abs() >= target)
            .expect("audible patch")
    };
    assert!(reach(&pad) > reach(&pluck));
    assert!(peak(&pluck[48_000..52_800]) <= 0.1 * peak(&pluck));
}
