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

#[test]
#[expect(
    clippy::cast_possible_truncation,
    reason = "compare the legacy oscillator at the same f32 output boundary"
)]
fn oscillator_unison_one_preserves_legacy_samples() {
    let mut default = dsp(
        "osc",
        &json!({"wave": "sine", "octave": 1, "semi": -2, "detune": 13, "level": 0.6}),
    );
    let mut explicit = dsp(
        "osc",
        &json!({"wave": "sine", "octave": 1, "semi": -2, "detune": 13, "level": 0.6,
                "unison": 1, "spread": 80}),
    );
    let offset = 12.0 - 2.0 + 13.0 / 100.0;
    let mut phase = 0.0;
    for i in 0..2048 {
        let pitch = if i < 1024 { 0.15 } else { -0.5 };
        let step = (440.0 * 2.0_f64.powf((60.0 - 69.0 + offset + pitch) / 12.0)
            / f64::from(ff_dsp::SAMPLE_RATE))
        .clamp(0.0, 0.49);
        let expected = ((std::f64::consts::TAU * phase).sin() * (0.6 - 0.125)) as f32;
        let inputs = [pitch, -0.125, 0.0];
        assert_eq!(
            default.sample(inputs, note(60, i)).to_bits(),
            expected.to_bits()
        );
        assert_eq!(
            explicit.sample(inputs, note(60, i)).to_bits(),
            expected.to_bits()
        );
        phase = (phase + step).fract();
    }
}

#[test]
fn oscillator_zero_spread_is_sample_exact() {
    let mut single = dsp("osc", &json!({"wave": "square"}));
    let mut unison = dsp("osc", &json!({"wave": "square", "unison": 7, "spread": 0}));
    for i in 0..2048 {
        let note = note(69, i);
        assert_eq!(
            unison.sample([0.0; 3], note).to_bits(),
            single.sample([0.0; 3], note).to_bits()
        );
    }
}

#[test]
fn oscillator_unison_spans_the_requested_cents() {
    let mut osc = dsp("osc", &json!({"wave": "sine", "unison": 5, "spread": 80}));
    let samples: Vec<_> = (0..48_000)
        .map(|i| osc.sample([0.0; 3], note(69, i)))
        .collect();
    let amplitude = |cents: f64| {
        let step = std::f64::consts::TAU * 440.0 * 2.0_f64.powf(cents / 1200.0)
            / f64::from(ff_dsp::SAMPLE_RATE);
        let (re, im) = samples
            .iter()
            .enumerate()
            .fold((0.0, 0.0), |(re, im), (i, &v)| {
                let (s, c) = (i as f64 * step).sin_cos();
                // Window the excerpt so nearby pitches do not leak into the probe.
                let window =
                    0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / samples.len() as f64).cos();
                (
                    re + f64::from(v) * window * c,
                    im + f64::from(v) * window * s,
                )
            });
        4.0 * re.hypot(im) / samples.len() as f64
    };
    for cents in [-40.0, -20.0, 0.0, 20.0, 40.0] {
        assert!(amplitude(cents) > 0.3, "missing voice at {cents} cents");
    }
    for cents in [-60.0, -30.0, 30.0, 60.0] {
        assert!(amplitude(cents) < 0.1, "unexpected voice at {cents} cents");
    }
}

fn oscillator_levels(mut osc: BlockDsp, midi: u8, samples: usize) -> (f64, f64) {
    let (mut peak, mut squares) = (0.0_f64, 0.0);
    for i in 0..samples {
        let v = f64::from(osc.sample([0.0; 3], note(midi, i)));
        peak = peak.max(v.abs());
        squares += v * v;
    }
    (peak, (squares / samples as f64).sqrt())
}

#[test]
fn oscillator_five_detuned_voices_keep_peak_and_rms_close() {
    for wave in ["saw", "square"] {
        let mut single = dsp("osc", &json!({"wave": wave}));
        let mut unison = dsp("osc", &json!({"wave": wave, "unison": 5}));
        assert_ne!(
            single.sample([0.0; 3], note(69, 0)).to_bits(),
            unison.sample([0.0; 3], note(69, 0)).to_bits(),
            "{wave} copies must start at different phases"
        );
        let (single_peak, single_rms) = oscillator_levels(single, 69, 96_000);
        let (unison_peak, unison_rms) = oscillator_levels(unison, 69, 96_000);
        let peak_db = 20.0 * (unison_peak / single_peak).log10();
        let rms_db = 20.0 * (unison_rms / single_rms).log10();
        assert!(peak_db.abs() < 2.5, "{wave} peak changed by {peak_db} dB");
        assert!(rms_db.abs() < 2.0, "{wave} RMS changed by {rms_db} dB");
    }
}

#[test]
fn oscillator_unison_keeps_short_bass_notes_close_in_level() {
    let samples = ff_dsp::SAMPLE_RATE as usize / 10;
    for midi in [33, 57] {
        for wave in ["square", "saw"] {
            let single = dsp("osc", &json!({"wave": wave}));
            let (_, single_rms) = oscillator_levels(single, midi, samples);
            for voices in 2..=7 {
                let unison = dsp("osc", &json!({"wave": wave, "unison": voices}));
                let (_, unison_rms) = oscillator_levels(unison, midi, samples);
                let rms_db = 20.0 * (unison_rms / single_rms).log10();
                assert!(
                    rms_db.abs() < 3.0,
                    "{wave} note {midi} with {voices} voices: RMS changed by {rms_db} dB"
                );
            }
        }
    }
}
