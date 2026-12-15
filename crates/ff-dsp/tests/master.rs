//! The master output stage and offline latency compensation.

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{Master, Render, SAMPLE_RATE, measure, render};

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn chord(tracks: usize, volume: &str) -> Document {
    let mut doc = Document::new(Project::new("chord"));
    for i in 1..=tracks {
        let track = format!("t{i}");
        edit(&mut doc, "track add", &[]);
        edit(&mut doc, "track volume", &[&track, volume]);
        for pitch in ["C3", "E3", "G3"] {
            edit(
                &mut doc,
                "note add",
                &[&track, pitch, "1", "2", "--vel", "127"],
            );
        }
    }
    doc
}

#[test]
fn stacked_tracks_stay_below_the_ceiling_only_with_limiting() {
    let mut doc = chord(8, "6");
    let limited = Render::new(doc.project(), None).measure();
    assert!(limited.peak_dbfs.unwrap() <= -1.0);
    assert_eq!(limited.clipped_samples, 0);
    assert!(limited.limiter_reduction_db < 0.0);
    edit(&mut doc, "master limiter", &["off"]);
    let raw = Render::new(doc.project(), None).measure();
    assert!(raw.peak_dbfs.unwrap() > -1.0);
    assert_eq!(raw.limiter_reduction_db.to_bits(), 0.0_f64.to_bits());
}

#[test]
fn limiter_drive_raises_mix_rms_at_the_ceiling_and_is_ignored_when_bypassed() {
    let mut doc = chord(1, "0");
    let clean = Render::new(doc.project(), None).measure();
    edit(&mut doc, "master limiter", &["on", "--gain-db", "18"]);
    let driven = Render::new(doc.project(), None).measure();
    assert!(driven.rms_dbfs.unwrap() > clean.rms_dbfs.unwrap());
    assert!(driven.lufs.unwrap() > clean.lufs.unwrap());
    assert!(driven.limiter_reduction_db < 0.0);
    let peak = driven.true_peak_dbtp.unwrap();
    assert!(
        (-2.5..=-1.0).contains(&peak),
        "driven mix peaked at {peak} dBTP"
    );
    assert_eq!(driven.clipped_samples, 0);

    edit(&mut doc, "master limiter", &["off"]);
    let bypassed = render(doc.project(), None);
    edit(&mut doc, "master limiter", &["--gain-db", "0"]);
    assert_eq!(bypassed, render(doc.project(), None));
}

#[test]
fn quiet_renders_keep_their_samples_length_and_onset() {
    let mut doc = chord(1, "-24");
    let limited = render(doc.project(), None);
    let level = Render::new(doc.project(), None).measure();
    assert!(level.peak_dbfs.unwrap() < -6.0);
    assert_eq!(level.limiter_reduction_db.to_bits(), 0.0_f64.to_bits());
    edit(&mut doc, "master limiter", &["off"]);
    let raw = render(doc.project(), None);
    edit(&mut doc, "master volume", &["0"]);
    assert_eq!(raw, render(doc.project(), None));
    assert_eq!(limited, raw);
    let onset = limited
        .as_chunks::<2>()
        .0
        .iter()
        .position(|frame| frame.iter().any(|&sample| sample != 0.0));
    assert!(
        matches!(onset, Some(24_000 | 24_001)),
        "onset was {onset:?}"
    );
}

#[test]
fn master_volume_scales_the_mix_but_not_the_isolated_track() {
    let mut doc = chord(1, "-24");
    let initial = render(doc.project(), Some(0.0));
    let track = |doc: &Document| {
        Render::track_range(
            doc.project(),
            "t1",
            Ticks::ZERO,
            None,
            Some(0.0),
            SAMPLE_RATE,
        )
        .expect("t1 exists")
        .measure()
    };
    let initial_track = track(&doc);
    edit(&mut doc, "master volume", &["-6"]);
    let attenuated = render(doc.project(), Some(0.0));
    assert_eq!(initial.len(), attenuated.len());
    for (sample, actual) in initial.into_iter().zip(attenuated) {
        let expected = f64::from(sample) * 10.0_f64.powf(-6.0 / 20.0);
        assert!((f64::from(actual) - expected).abs() <= expected.abs() * 1e-6);
    }
    assert_eq!(initial_track, track(&doc));
}

#[test]
fn master_eq_changes_the_render_before_limiting_and_can_be_undone() {
    let mut doc = chord(8, "6");
    let dry = render(doc.project(), Some(0.0));
    edit(&mut doc, "master effect add", &["eq"]);
    edit(&mut doc, "master effect set", &["eq1.low_gain", "18"]);
    let wet = render(doc.project(), Some(0.0));
    assert_ne!(dry, wet);
    assert_eq!(dry.len(), wet.len());
    assert!(
        Render::new(doc.project(), None)
            .measure()
            .peak_dbfs
            .unwrap()
            <= -1.0
    );
    edit(&mut doc, "master effect bypass", &["eq1", "on"]);
    assert_eq!(dry, render(doc.project(), Some(0.0)));
    doc.undo().unwrap();
    assert_eq!(wet, render(doc.project(), Some(0.0)));
}

fn limited_frames(input: &[[f32; 2]], rate: u32) -> Vec<f32> {
    let mut master = Master::new(Project::new("inter-sample peaks").master(), rate);
    let latency = master.latency();
    assert_eq!(latency, (rate as usize + 500) / 1_000);
    input
        .iter()
        .copied()
        .chain(std::iter::repeat_n([0.0; 2], latency))
        .map(|frame| master.process(frame))
        .skip(latency)
        .flatten()
        .collect()
}

#[test]
fn limiter_catches_inter_sample_peaks_at_each_rate() {
    for rate in [44_100, 48_000, 96_000] {
        // Fs/4 cosine at π/4: sampled peaks are about -1.4 dBFS, but the
        // crests between them rise above full scale, even before limiting.
        let input: Vec<_> = (0..1024)
            .map(|i| [0.25, [0.85, -0.85, -0.85, 0.85][i % 4]])
            .collect();
        let raw = measure(input.as_flattened(), rate);
        assert!(raw.peak_dbfs.unwrap() < -1.0);
        assert!(raw.true_peak_dbtp.unwrap() > 0.0);

        let output = limited_frames(&input, rate);
        let peak = measure(&output, rate).true_peak_dbtp.unwrap();
        assert!(peak <= -1.0, "{rate} Hz: {peak} dBTP");
        assert!(
            peak > -1.1,
            "{rate} Hz: excessive attenuation to {peak} dBTP"
        );
        assert!(
            output[512].abs() < 0.25,
            "the right channel must duck the left"
        );

        let quiet: Vec<_> = input.iter().map(|frame| frame.map(|x| x * 0.5)).collect();
        let unchanged = limited_frames(&quiet, rate);
        assert_eq!(unchanged.len(), quiet.as_flattened().len());
        for (&actual, &expected) in unchanged.iter().zip(quiet.as_flattened()) {
            assert_eq!(actual.to_bits(), expected.to_bits(), "{rate} Hz");
        }
    }
}

#[test]
fn below_ceiling_bass_stays_bit_identical() {
    for rate in [44_100, 48_000, 96_000] {
        let input: Vec<_> = (0..(rate / 10))
            .map(|i| {
                let time = f64::from(i) / f64::from(rate);
                let level = 10.0_f64.powf(-1.5 / 20.0);
                #[expect(clippy::cast_possible_truncation, reason = "audio samples are f32")]
                let sample = (level * (std::f64::consts::TAU * 100.0 * time).sin()) as f32;
                [sample, -sample]
            })
            .collect();
        let raw = measure(input.as_flattened(), rate).true_peak_dbtp.unwrap();
        assert!((-1.51..=-1.48).contains(&raw), "{rate} Hz: {raw} dBTP");
        let output = limited_frames(&input, rate);
        let changed = output
            .iter()
            .zip(input.as_flattened())
            .position(|(&actual, &expected)| actual.to_bits() != expected.to_bits());
        assert_eq!(changed, None, "{rate} Hz, input {raw} dBTP");
    }
}

#[test]
fn limiter_does_not_drop_out_on_a_hot_burst() {
    let mut master = Master::new(Project::new("hot burst").master(), 48_000);
    let latency = master.latency();
    let audio: Vec<_> = (0..960_u16)
        .map(|i| {
            let phase = std::f64::consts::TAU * 1000.0 * f64::from(i) / 48_000.0;
            #[expect(clippy::cast_possible_truncation, reason = "audio samples are f32")]
            let quiet = (0.5 * phase.sin()) as f32;
            let main = if (500..600).contains(&i) {
                if i % 2 == 0 { 3.0 } else { -3.0 }
            } else {
                quiet
            };
            [main, 0.1]
        })
        .chain(std::iter::repeat_n([0.0; 2], latency))
        .map(|frame| master.process(frame))
        .skip(latency)
        .collect();
    let reduction = master.max_reduction_db();
    assert!(reduction.is_finite(), "{reduction} dB gain reduction");
    // The low steady channel exposes the shared gain even at zero crossings.
    assert!(audio.iter().all(|frame| frame[1] > 0.02));
    let peak = measure(audio.as_flattened(), 48_000)
        .true_peak_dbtp
        .unwrap();
    assert!(peak <= -1.0, "{peak} dBTP");
}

#[test]
fn sharp_transitions_and_the_last_frames_respect_the_true_peak_ceiling() {
    for rate in [44_100, 48_000, 96_000] {
        for burst_start in [200, 510] {
            let mut input = [[0.0; 2]; 512];
            // A two-sample pulse peaks at its midpoint. Test it both as a
            // transition out of a quiet bed and at the very end of the output.
            input[32..burst_start].fill([0.15, -0.15]);
            input[burst_start..burst_start + 2].fill([0.85, -0.85]);
            let raw = measure(input.as_flattened(), rate);
            assert!(raw.peak_dbfs.unwrap() < -1.0);
            assert!(raw.true_peak_dbtp.unwrap() > -1.0);
            let output = limited_frames(&input, rate);
            assert_eq!(output.len(), input.as_flattened().len());
            let peak = measure(&output, rate).true_peak_dbtp.unwrap();
            assert!((-1.5..=-1.0).contains(&peak), "{rate} Hz: {peak} dBTP");
            assert!(output[burst_start * 2] > 0.6);
        }
    }
}

#[test]
fn render_cutoff_does_not_exceed_the_ceiling_on_a_sustained_note() {
    let mut doc = Document::new(Project::new("loud sustained note"));
    edit(&mut doc, "patch new", &["direct"]);
    edit(&mut doc, "cable add", &["direct", "note.vel", "out.in"]);
    edit(&mut doc, "track add", &["lead", "--patch", "direct"]);
    edit(&mut doc, "master limiter", &["on", "--gain-db", "18"]);
    edit(
        &mut doc,
        "note add",
        &["t1", "C4", "0", "8", "--vel", "127"],
    );
    let report = Render::range(
        doc.project(),
        Ticks::ZERO,
        Some("1".parse().unwrap()),
        Some(0.0),
        SAMPLE_RATE,
    )
    .measure();
    assert_eq!(report.duration_s.to_bits(), 0.5_f64.to_bits());
    let peak = report.true_peak_dbtp.unwrap();
    assert!((-1.1..=-1.0).contains(&peak), "{peak} dBTP");
}

#[test]
fn lookahead_ducks_before_a_stereo_impulse_and_then_releases() {
    let ceiling = 10.0_f64.powf(-1.0 / 20.0);
    for rate in [44_100, 48_000, 96_000] {
        let mut master = Master::new(Project::new("impulse").master(), rate);
        let latency = master.latency();
        assert_eq!(latency, (rate as usize + 500) / 1_000);
        let floor = [0.25, -0.25];
        for _ in 0..latency {
            assert_eq!(master.process(floor), [0.0; 2]);
        }
        let before = master.process([0.0, -1.0]);
        assert!(before[0] < floor[0]);
        assert_eq!(before[0].to_bits(), (-before[1]).to_bits());
        for _ in 1..latency {
            master.process(floor);
        }
        let impulse = f64::from(master.process(floor)[1].abs());
        assert!(impulse <= ceiling && impulse > ceiling - 1e-6);
        assert!((master.max_reduction_db() + 1.0).abs() < 1e-6);
        for _ in 0..rate / 2 {
            master.process(floor);
        }
        let released = 20.0 * (f64::from(master.process(floor)[0]) / f64::from(floor[0])).log10();
        assert!(released.abs() < 0.1);
    }
}
