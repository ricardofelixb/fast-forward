//! Factory patches must be available without embedding project copies and sound distinct.
use std::f64::consts::TAU;

use ff_core::{CatalogOrigin, Command, Document, KitPreview, Project, factory_patches};
use ff_dsp::{AudioPool, Audition, Mixer, SAMPLE_RATE, measure, render};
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

fn hit(project: &Project, sound: &str, note: u8, velocity: u8, beats: u8) -> Vec<f32> {
    let notes = [json!({"id":"n1","pitch":note,"start":0,"length":beats,"vel":velocity})];
    render(&song(project, sound, &notes, beats), Some(0.0))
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
fn basic_melodic_patches_have_a_usable_level_and_distinct_spectrum() {
    let mut centroids = [0.0; 6];
    for (i, name) in ["init", "pad", "sub-bass", "pluck", "lead", "keys"]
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
    let pad = play("pad", &[60]);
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

const PADS: [(u8, &str, &str, u8); 8] = [
    (36, "Kick", "kick", 31),
    (37, "Rim", "rim", 82),
    (38, "Snare", "snare", 50),
    (39, "Clap", "clap", 60),
    (42, "Closed Hat", "closed-hat", 79),
    (45, "Low Tom", "tom", 43),
    (46, "Open Hat", "open-hat", 82),
    (50, "High Tom", "tom", 50),
];

#[test]
fn factory_drums_route_all_eight_held_hits_to_embedded_graphs() {
    let project = Project::new("Kits");
    let reference = "factory:drums";
    let (kit, id) = project.resolve_kit(reference).unwrap();
    assert_eq!(id.origin, CatalogOrigin::Factory);
    assert_eq!(kit.pads().len(), PADS.len());
    for (pad, (note, label, name, pitch)) in kit.pads().iter().zip(PADS) {
        let (_, target) = project.resolve_pad(id.origin, pad).unwrap();
        assert_eq!(target.origin, CatalogOrigin::Factory);
        assert_eq!(target.name, name);
        assert_eq!(
            (pad.note.midi(), pad.label.as_str(), pad.pitch.midi()),
            (note, label, pitch)
        );
        let audio = hit(&project, reference, note, 100, 5);
        assert_held_bounds(&audio, label);
        let first_second = 2 * SAMPLE_RATE as usize;
        assert!(
            peak(&hit(&project, reference, note, 40, 2)) < 0.5 * peak(&audio[..first_second]),
            "{label} did not respond to velocity"
        );
        assert_eq!(
            audio[..first_second],
            hit(&project, &target.reference(), pitch, 100, 2),
            "{label} did not play the mapped graph and pitch"
        );
    }
    assert!(
        hit(&project, reference, 41, 100, 1)
            .iter()
            .all(|&x| x == 0.0)
    );
}

fn assert_held_bounds(audio: &[f32], pad: &str) {
    assert!(audio.iter().all(|x| x.is_finite()), "{pad}");
    let dbfs = 20.0 * peak(audio).log10();
    assert!((-30.0..=-1.0).contains(&dbfs), "{pad}: {dbfs} dBFS");
    assert!(
        peak(&audio[4 * SAMPLE_RATE as usize..]) < 10.0_f32.powf(-50.0 / 20.0),
        "{pad} did not decay on a held note"
    );
}

#[test]
fn factory_hits_do_not_duplicate_graphs_under_other_names() {
    for graph in factory_patches() {
        for other in factory_patches()
            .iter()
            .filter(|other| other.name() != graph.name())
        {
            assert!(
                graph.blocks() != other.blocks() || graph.cables() != other.cables(),
                "{} duplicates {}. Reference the same graph instead.",
                graph.name(),
                other.name()
            );
        }
    }
}

#[test]
fn copied_rack_and_factory_rack_ignore_a_project_patch_shadow() {
    let mut doc = Document::new(Project::new("Shadow"));
    let factory = "factory:drums";
    let notes: Vec<_> = PADS.iter().enumerate().map(|(i, (note, ..))| {
        json!({"id":format!("n{}", i + 1),"pitch":note,"start":i,"length":0.5,"vel":100})
    }).collect();
    let groove =
        |project: &Project, rack: &str| render(&song(project, rack, &notes, 8), Some(0.05));
    let original = groove(doc.project(), factory);
    doc.execute(Command::KitNew {
        name: "copy".into(),
        from: Some(factory.into()),
    })
    .unwrap();
    let mut data = serde_json::to_value(doc.project()).unwrap();
    data["patches"] = json!([{"name":"kick","blocks":[],"cables":[]}]);
    let project: Project = serde_json::from_value(data).unwrap();
    assert_eq!(project.patch("kick").unwrap().blocks(), []);
    let (kit, _) = project.resolve_kit(factory).unwrap();
    let (copy, _) = project.resolve_kit("copy").unwrap();
    for (pad, copied) in kit.pads().iter().zip(copy.pads()) {
        assert_eq!(copied.patch, format!("factory:{}", pad.patch));
        assert_eq!(copied.note, pad.note);
        assert_eq!(copied.label, pad.label);
        assert_eq!(copied.pitch, pad.pitch);
    }
    assert_eq!(copy.pads().len(), kit.pads().len());
    assert_eq!(original, groove(&project, factory));
    assert_eq!(original, groove(&project, "copy"));
}

fn preview_audio(project: &Project, reference: &str) -> Vec<f32> {
    let (kit, id) = project.resolve_kit(reference).expect("embedded kit");
    let recipe = KitPreview::new(kit, None).expect("populated kit");
    let audition = Audition::kit(
        recipe,
        kit.pads().iter().map(|pad| {
            (
                pad,
                project.pad_patch(id.origin, pad).expect("embedded hit"),
            )
        }),
        SAMPLE_RATE,
        &AudioPool::default(),
    );
    let mut mixer = Mixer::live(project, SAMPLE_RATE);
    mixer.audition(audition);
    let frames = recipe.duration_ms() as usize * SAMPLE_RATE as usize / 1000;
    let mut audio = vec![0.0; frames * 2];
    mixer.process(&mut audio);
    audio
}

#[test]
fn factory_drums_preview_repeats_and_leaves_headroom() {
    let mut data = serde_json::to_value(Project::new("Audition")).unwrap();
    data["master"]["limiter"] = json!(false);
    let project = serde_json::from_value(data).unwrap();
    let reference = "factory:drums";
    let audio = preview_audio(&project, reference);
    assert_eq!(audio, preview_audio(&project, reference));
    let report = measure(&audio, SAMPLE_RATE);
    assert!(!report.silent && audio.iter().all(|x| x.is_finite()));
    assert!(peak(&audio) < 1.0 && report.clipped_samples == 0);
}
