//! Factory patches must be available without embedding project copies and sound distinct.
use std::{collections::BTreeSet, f64::consts::TAU};

use ff_core::{CatalogOrigin, Command, Document, Project, factory_patches};
use ff_dsp::{SAMPLE_RATE, render};
use serde_json::json;

fn play(patch: &str, pitches: &[u8]) -> Vec<f32> {
    let notes: Vec<_> = pitches.iter().enumerate().map(|(i, pitch)| {
        json!({"id":format!("n{}", i + 1),"pitch":pitch,"start":0,"length":4,"vel":100})
    }).collect();
    let project = song(&Project::new("Factory"), patch, &notes, 4);

    assert!(
        project
            .patch(patch)
            .expect("the named factory patch is embedded")
            .reaches_output()
    );
    render(&project, Some(0.0)).into_iter().step_by(2).collect()
}

fn song(project: &Project, sound: &str, notes: &[serde_json::Value], beats: u8) -> Project {
    let mut data = serde_json::to_value(project).expect("project serializes");
    data["tempo"] = json!(120);
    data["master"]["limiter"] = json!(false);
    data["tracks"] = json!([{"id":"t1","name":"Factory","kind":"notes","patch":sound,"volume_db":0,
        "muted":false,"pan":0.0,"soloed":false,"sends":[],"automation":[],"clips":[{"id":"c1","start":0,"length":beats,"loops":1,"audio":null,"notes":notes}]}]);
    data["next_id"] = json!({"track":2,"clip":2,"note":notes.len() + 1,"return":1});
    serde_json::from_value(data).expect("factory sound resolves on load")
}

fn hit(project: &Project, sound: &str, note: u8, velocity: u8) -> Vec<f32> {
    let notes = [json!({"id":"n1","pitch":note,"start":0,"length":6,"vel":velocity})];
    render(&song(project, sound, &notes, 6), Some(0.0))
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

const ROLES: [(u8, &str); 8] = [
    (36, "Kick"),
    (37, "Rim"),
    (38, "Snare"),
    (39, "Clap"),
    (42, "Closed Hat"),
    (45, "Low Tom"),
    (46, "Open Hat"),
    (50, "High Tom"),
];

#[test]
fn factory_racks_route_all_eight_held_hits_to_embedded_graphs() {
    let project = Project::new("Kits");
    let mut used = BTreeSet::new();
    for (family, pitches) in [
        ("studio", [31, 82, 50, 60, 79, 43, 82, 50]),
        ("boom", [29, 82, 46, 60, 73, 43, 82, 50]),
        ("chip", [36, 82, 57, 60, 93, 43, 82, 50]),
        ("velvet", [32, 82, 48, 60, 78, 43, 82, 50]),
    ] {
        let reference = format!("factory:rack-{family}");
        let (kit, id) = project.resolve_kit(&reference).unwrap();
        assert_eq!(id.origin, CatalogOrigin::Factory);
        assert_eq!(kit.pads().len(), ROLES.len(), "{reference}");
        for ((pad, (note, label)), pitch) in kit.pads().iter().zip(ROLES).zip(pitches) {
            let (_, target) = project.resolve_pad(id.origin, pad).unwrap();
            let (voice_family, role) = match note {
                36 => (family, "kick"),
                38 => (family, "snare"),
                42 => (family, "closed-hat"),
                37 => ("studio", "rim"),
                39 => ("studio", "clap"),
                46 => ("studio", "open-hat"),
                _ => ("studio", "tom"),
            };
            assert_eq!(target.origin, CatalogOrigin::Factory);
            assert_eq!(target.name, format!("hit-{voice_family}-{role}"));
            assert_eq!(
                (pad.note.midi(), pad.label.as_str(), pad.pitch.midi()),
                (note, label, pitch)
            );
            used.insert(target.name);

            let audio = hit(&project, &reference, note, 100);
            assert!(audio.iter().all(|x| x.is_finite()), "{reference} {label}");
            let dbfs = 20.0 * peak(&audio).log10();
            assert!(
                (-30.0..=-1.0).contains(&dbfs),
                "{reference} {label}: {dbfs} dBFS"
            );
            assert!(
                peak(&audio[4 * SAMPLE_RATE as usize..]) < 10.0_f32.powf(-50.0 / 20.0),
                "{reference} {label} did not decay on a held note"
            );
            assert!(
                peak(&hit(&project, &reference, note, 40)) < 0.5 * peak(&audio),
                "{reference} {label} did not respond to velocity"
            );
            assert_eq!(
                audio,
                hit(&project, &target.reference(), pitch, 100),
                "{reference} {label} did not play the mapped graph and pitch"
            );
        }
        assert!(hit(&project, &reference, 41, 100).iter().all(|&x| x == 0.0));
    }
    let registered: Vec<_> = factory_patches()
        .iter()
        .map(ff_core::Patch::name)
        .filter(|name| name.starts_with("hit-"))
        .collect();
    assert_eq!(
        registered.len(),
        used.len(),
        "duplicate or unused support graph"
    );
    assert_eq!(registered.into_iter().collect::<BTreeSet<_>>(), used);
}

#[test]
fn copied_rack_and_factory_rack_ignore_a_project_patch_shadow() {
    let mut doc = Document::new(Project::new("Shadow"));
    let factory = "factory:rack-studio";
    let original = hit(doc.project(), factory, 36, 100);
    doc.execute(Command::KitNew {
        name: "copy".into(),
        from: Some(factory.into()),
    })
    .unwrap();
    let mut data = serde_json::to_value(doc.project()).unwrap();
    data["patches"] = json!([{"name":"hit-studio-kick","blocks":[],"cables":[]}]);
    let project: Project = serde_json::from_value(data).unwrap();
    assert!(
        project
            .patch("hit-studio-kick")
            .unwrap()
            .blocks()
            .is_empty()
    );
    let (kit, _) = project.resolve_kit(factory).unwrap();
    let (copy, _) = project.resolve_kit("copy").unwrap();
    for (pad, copied) in kit.pads().iter().zip(copy.pads()) {
        assert_eq!(copied.patch, format!("factory:{}", pad.patch));
        assert_eq!(copied.note, pad.note);
        assert_eq!(copied.label, pad.label);
        assert_eq!(copied.pitch, pad.pitch);
    }
    assert_eq!(original, hit(&project, factory, 36, 100));
    assert_eq!(original, hit(&project, "copy", 36, 100));
}
