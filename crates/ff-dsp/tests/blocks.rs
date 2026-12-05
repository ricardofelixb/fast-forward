//! Per-block DSP behavior and catalog coverage.
use ff_core::{BlockParamType, Patch, block_catalog};
use ff_dsp::blocks::{BlockDsp, NoteFrame};
use serde_json::{Value, json};

fn dsp(kind: &str, params: &Value) -> BlockDsp {
    let patch: Patch = serde_json::from_value(json!({
        "name": "unit", "blocks": [{"id": "unit", "kind": kind, "params": params}], "cables": []
    }))
    .expect("fixture has valid settings");
    BlockDsp::new(&patch.blocks()[0])
}

fn note(midi: u8, age: usize) -> NoteFrame {
    NoteFrame {
        midi,
        velocity: 1.0,
        age,
        held: 48_000,
    }
}

#[test]
fn catalog_parameters_are_bound_to_dsp() {
    for spec in block_catalog().iter().filter(|spec| spec.scope == "voice") {
        // Construction checks that each editable parameter was read by the DSP binding.
        let node = dsp(spec.name, &json!({}));
        for port in spec.inputs {
            assert!(node.input(port).is_some());
        }
        for param in spec.params {
            assert_eq!(node.input(param.name).is_some(), param.modulation.is_some());
            if matches!(param.ty, BlockParamType::Modulation) {
                assert!(node.input(param.name).is_some());
            }
        }
    }
}

fn filter_energy(mode: &str, hz: f64, midi: u8) -> f64 {
    let mut filter = dsp(
        "filter",
        &json!({"mode": mode, "cutoff": 1000, "keytrack": 1}),
    );
    let omega = std::f64::consts::TAU * hz / 48_000.0;
    (0..4800)
        .map(|i| {
            let y = filter.sample([f64::sin(f64::from(i) * omega), 0.0, 0.0], note(midi, 0));
            if i > 2400 { f64::from(y).powi(2) } else { 0.0 }
        })
        .sum()
}

#[test]
fn filter_modes_and_keytrack_move_the_passband() {
    assert!(filter_energy("lowpass", 100.0, 60) > filter_energy("lowpass", 8000.0, 60) * 20.0);
    assert!(filter_energy("highpass", 8000.0, 60) > filter_energy("highpass", 100.0, 60) * 20.0);
    let center = filter_energy("bandpass", 1000.0, 60);
    assert!(center > filter_energy("bandpass", 100.0, 60) * 10.0);
    assert!(center > filter_energy("bandpass", 8000.0, 60) * 10.0);
    assert!(filter_energy("lowpass", 2000.0, 72) > filter_energy("lowpass", 2000.0, 60) * 4.0);
}

#[test]
fn filter_stays_stable_with_extreme_modulation() {
    let mut filter = dsp("filter", &json!({"cutoff": 20, "resonance": 1}));
    for i in 0..48_000 {
        let modulation = if i % 2 == 0 { -1000.0 } else { 1000.0 };
        let output = filter.sample([f64::from(i == 0), modulation, 0.0], note(60, 0));
        assert!(
            output.is_finite() && output.abs() < 20.0,
            "sample {i}: {output}"
        );
    }
}

#[test]
fn lfo_rate_amp_cv_and_seeded_noise() {
    let mut lfo = dsp("lfo", &json!({"rate": 10}));
    let samples: Vec<_> = (0..4800)
        .map(|i| lfo.sample([0.0; 3], note(60, i)))
        .collect();
    assert!(samples[1200] > 0.99 && samples[3600] < -0.99);
    let mut amp = dsp("amp", &json!({"gain": 2}));
    assert!((amp.sample([0.5, 0.2, 0.0], note(60, 0)) - 0.2).abs() < f32::EPSILON);
    let mut a = dsp("noise", &json!({}));
    let mut b = a;
    a.seed(3);
    b.seed(3);
    let first = a.sample([0.0; 3], note(60, 0));
    assert_eq!(first.to_bits(), b.sample([0.0; 3], note(60, 0)).to_bits());
    assert_ne!(first.to_bits(), a.sample([0.0; 3], note(60, 1)).to_bits());
}

#[test]
fn oscillator_shapes_produce_distinct_samples() {
    let mut shapes = std::collections::BTreeSet::new();
    for wave in ["saw", "sine", "triangle", "square"] {
        let mut osc = dsp(
            "osc",
            &json!({"wave": wave, "octave": 1, "semi": -1, "detune": 10}),
        );
        let shape: Vec<_> = (0..512)
            .map(|i| osc.sample([0.0; 3], note(60, i)).to_bits())
            .collect();
        assert!(shapes.insert(shape));
    }
}
