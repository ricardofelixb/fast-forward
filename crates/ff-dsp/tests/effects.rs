//! Track effects exercised through patch graphs and offline rendering.
use ff_core::Project;
use ff_dsp::{SAMPLE_RATE, render};
use serde_json::{Value, json};

fn song(level: f64, length: f64, effects: &[(&str, Value)]) -> Project {
    let mut blocks =
        vec![json!({"id":"osc", "kind":"osc", "params":{"wave":"sine", "level":level}})];
    let mut cables = Vec::new();
    let mut source = "osc.out".to_owned();
    for (i, (kind, params)) in effects.iter().enumerate() {
        let id = format!("fx{i}");
        blocks.push(json!({"id":id, "kind":kind, "params":params}));
        cables.push(json!({"from":source, "to":format!("{id}.in")}));
        source = format!("{id}.out");
    }
    cables.push(json!({"from":source, "to":"out.in"}));
    let mut project = serde_json::to_value(Project::new("effects")).expect("project serializes");
    project["patches"] = json!([{"name":"effect", "blocks":blocks,"cables":cables}]);
    project["tracks"] = json!([{"id":"t1","name":"Test","kind":"notes","patch":"effect","volume_db":0.0,
        "muted":false,"pan":0.0,"soloed":false,"sends":[],"automation":[],"clips":[{"id":"c1","start":0,"length":4,"loops":1,"audio":null,
            "notes":[{"id":"n1","pitch":69,"start":0,"length":length,"vel":100}]}]}]);
    project["next_id"] = json!({"track":2,"clip":2,"note":2,"return":1});
    serde_json::from_value(project).expect("valid test project")
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().map(|x| x.abs()).fold(0.0, f32::max)
}

#[test]
fn reverb_extends_the_tail_but_dry_effects_are_transparent() {
    let plain = render(&song(1.0, 1.0, &[]), None);
    assert_eq!(plain.len() / 2, 24_000 + 240 + 4_800);
    let wet = render(&song(1.0, 1.0, &[("reverb", json!({}))]), None);
    assert!(wet.len() > plain.len());
    assert!(peak(&wet[plain.len()..]) > 10.0_f32.powf(-90.0 / 20.0));
    assert!(peak(&wet[wet.len() - 9_600..]) < 10.0_f32.powf(-90.0 / 20.0));
    for kind in ["reverb", "delay", "drive", "chorus"] {
        let dry = render(&song(1.0, 1.0, &[(kind, json!({"mix":0}))]), None);
        assert_eq!(plain, dry, "{kind}");
    }
}

#[test]
fn chorus_decorrelates_a_mono_patch() {
    let wet = render(&song(1.0, 2.0, &[("chorus", json!({}))]), None);
    let mut power = [0.0; 2];
    let mut cross = 0.0;
    for &[left, right] in wet.as_chunks::<2>().0 {
        let (left, right) = (f64::from(left), f64::from(right));
        power[0] += left * left;
        power[1] += right * right;
        cross += left * right;
    }
    assert!(power.into_iter().all(|p| p > 1.0));
    let correlation = cross / (power[0] * power[1]).sqrt();
    assert!(correlation.abs() < 0.95, "correlation: {correlation}");
}

#[test]
fn delay_preserves_the_original_echo_at_zero_spread_and_offsets_it_at_full_spread() {
    let echo = |spread: Option<f64>| {
        let mut params = json!({"time":0.5,"feedback":0,"mix":0.5});
        if let Some(spread) = spread {
            params["spread"] = json!(spread);
        }
        render(&song(1.0, 0.1, &[("delay", params)]), None)
    };
    let wet = echo(None);
    assert_eq!(wet, echo(Some(0.0)));
    // The default still plays both echoes together after a half-second gap.
    assert!(peak(&wet[6_000..48_000]) < f32::EPSILON);
    assert_eq!(&wet[..5_280], &wet[48_000..53_280]);
    assert!(peak(&wet[53_280..]) < f32::EPSILON);
    assert!((31_400..=31_440).contains(&(wet.len() / 2)));

    let wide = echo(Some(1.0));
    for (i, &[left, right]) in wet[..5_280].as_chunks::<2>().0.iter().enumerate() {
        let i = i * 2;
        assert_eq!(wide[24_000 + i..24_002 + i], [0.0, right]);
        assert_eq!(wide[48_000 + i..48_002 + i], [left, 0.0]);
    }
}

#[test]
fn drive_adds_harmonics_without_a_three_db_jump() {
    let measure = |amount| {
        let audio = render(
            &song(1.0, 1.0, &[("drive", json!({"amount":amount}))]),
            Some(0.0),
        );
        let window = &audio[..9_600]; // 44 complete cycles at 440 Hz.
        let mut third = 0.0;
        let mut power = 0.0;
        for (i, [x, _]) in window.as_chunks::<2>().0.iter().enumerate() {
            let x = f64::from(*x);
            power += x * x;
            third += x * (std::f64::consts::TAU * 1320.0 * i as f64 / f64::from(SAMPLE_RATE)).sin();
        }
        (third.abs(), power)
    };
    let (dry_third, dry_power) = measure(0);
    let (wet_third, wet_power) = measure(1);
    assert!(wet_third > dry_third + 0.5);
    assert!((10.0 * (wet_power / dry_power).log10()).abs() < 3.0);
}

#[test]
fn the_effect_stage_bounds_hot_signals_and_the_automatic_tail_is_capped() {
    for (kind, params) in [
        ("drive", json!({"amount":1,"mix":0.5})),
        ("delay", json!({"time":0.01,"feedback":0.95,"mix":0.5})),
        ("reverb", json!({"size":1,"damp":0,"mix":0.5})),
    ] {
        let mut data = serde_json::to_value(song(1.0, 1.0, &[(kind, params)])).unwrap();
        let notes = &mut data["tracks"][0]["clips"][0]["notes"];
        let note = notes[0].clone();
        *notes = Value::Array(
            (1..=16)
                .map(|i| {
                    let mut note = note.clone();
                    note["id"] = json!(format!("n{i}"));
                    note
                })
                .collect(),
        );
        data["next_id"]["note"] = json!(17);
        let song = serde_json::from_value(data).unwrap();
        let audio = render(&song, None);
        assert!(
            (0.1..1.0).contains(&peak(&audio)),
            "{kind}: {}",
            peak(&audio)
        );
    }
    let audio = render(
        &song(
            1.0,
            1.0,
            &[("delay", json!({"time":2,"feedback":0.95,"mix":1}))],
        ),
        None,
    );
    assert_eq!(audio.len() / 2, 24_000 + 30 * 48_000);
}
