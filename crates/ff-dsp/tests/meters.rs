//! Live strip peaks and offline return isolation.
#![forbid(unsafe_code)]

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{
    AudioPool, EqSpectrumTap, LIVE_SPECTRUM_WINDOW, LiveSpectrum, METER_STAGE_SLOTS, MeterBank,
    MeterFrame, Mixer, Render, SAMPLE_RATE, live_changes, render,
};

fn compare_paths(bank: &MeterBank, frame: &mut MeterFrame) {
    bank.read_into(frame);
    let reading = bank.read();
    assert_eq!(frame.strips().count(), reading.strips.len());
    for strip in reading.strips.iter().chain([&reading.master]) {
        assert_eq!(
            frame.level(&strip.id).map(f32::to_bits),
            [strip.left.to_bits(), strip.right.to_bits()]
        );
        assert_eq!(
            frame.chain_input(&strip.id).map(f32::to_bits),
            strip.chain_input.map(f32::to_bits)
        );
        let frame_stages: Vec<_> = frame.stages_for(&strip.id).collect();
        assert_eq!(frame_stages.len(), strip.stages.len());
        for ((stage_id, stage_reading), owned) in frame_stages.iter().zip(&strip.stages) {
            assert_eq!(*stage_id, owned.id);
            assert_eq!(
                stage_reading.peaks.map(f32::to_bits),
                [owned.left.to_bits(), owned.right.to_bits()]
            );
            assert_eq!(
                stage_reading.reduction_db.map(f32::to_bits),
                owned.reduction_db.map(f32::to_bits)
            );
            assert_eq!(frame.stage(&strip.id, &owned.id), Some(*stage_reading));
            assert_eq!(
                frame.stage_level(&strip.id, &owned.id).map(f32::to_bits),
                [owned.left.to_bits(), owned.right.to_bits()]
            );
            assert_eq!(
                frame
                    .stage_reduction(&strip.id, &owned.id)
                    .map(f32::to_bits),
                owned.reduction_db.map(f32::to_bits)
            );
        }
    }
    assert_eq!(
        frame.visible_reduction().map(f32::to_bits),
        reading.visible_reduction().map(f32::to_bits)
    );
    assert_eq!(frame.active(), reading.active());
}

fn edit(doc: &mut Document, name: &str, args: &[&str]) {
    doc.execute(Command::parse_text(name, args).expect("valid meter command"))
        .expect("valid meter edit");
}

fn song() -> Document {
    let mut doc = Document::new(Project::new("meters"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "track volume", &["t1", "-6"]);
    edit(&mut doc, "note add", &["t1", "C4", "0", "1"]);
    doc
}

#[test]
fn live_peaks_follow_the_fader_pan_and_post_limiter_output() {
    let mut doc = song();
    let mut frame = MeterFrame::default();
    edit(&mut doc, "master volume", &["-3"]);
    for pan in ["0", "-1"] {
        edit(&mut doc, "track pan", &["t1", pan]);
        let mut mixer = Mixer::live(doc.project(), SAMPLE_RATE);
        mixer.keyboard(doc.project().tracks()[0].key(), 60, 100);
        let mut audio = [0.0_f32; 2048];
        mixer.process(&mut audio);
        let bank = MeterBank::default();
        mixer.publish_meters(&bank, audio.len() / 2);
        compare_paths(&bank, &mut frame);
        let reading = bank.read();
        let strip = &reading.strips[0];
        let peak = |channel| {
            audio
                .iter()
                .skip(channel)
                .step_by(2)
                .copied()
                .map(f32::abs)
                .fold(0.0, f32::max)
        };
        assert_eq!(strip.id, "t1");
        assert!(strip.left > 0.0);
        assert_eq!(reading.master.left.to_bits(), peak(0).to_bits());
        assert_eq!(reading.master.right.to_bits(), peak(1).to_bits());
        assert!((strip.left * 10.0_f32.powf(-3.0 / 20.0) - peak(0)).abs() < 1e-6);
        if pan == "0" {
            assert_eq!(strip.left.to_bits(), strip.right.to_bits());
        } else {
            assert_eq!(strip.right.to_bits(), 0);
        }
    }
}

#[test]
fn a_silent_strip_falls_twenty_db_per_second_then_reaches_zero() {
    let mut doc = song();
    let bank = MeterBank::default();
    let mut mixer = Mixer::live(doc.project(), SAMPLE_RATE);
    let mut audio = vec![0.0; 2 * SAMPLE_RATE as usize];
    mixer.keyboard(doc.project().tracks()[0].key(), 60, 100);
    mixer.process(&mut audio);
    mixer.publish_meters(&bank, audio.len() / 2);
    let before = doc.project().clone();
    edit(&mut doc, "track mute", &["t1", "on"]);
    let pool = AudioPool::default();
    for change in live_changes(&before, doc.project(), SAMPLE_RATE, (&pool, &pool)) {
        let _retired = mixer.change(change, 0, |_| 0.0);
    }
    mixer.process(&mut audio);
    mixer.publish_meters(&bank, audio.len() / 2);
    let mut previous = bank.read().strips[0].left;
    assert!(previous > 0.0);
    for _ in 0..7 {
        mixer.process(&mut audio);
        mixer.publish_meters(&bank, audio.len() / 2);
        let level = bank.read().strips[0].left;
        let next = previous * 0.1;
        if next < 1e-6 {
            assert_eq!(level.to_bits(), 0);
        } else {
            assert!((level / previous - 0.1).abs() < 1e-6);
        }
        assert!(level <= previous);
        previous = level;
    }
    assert_eq!(previous.to_bits(), 0);
}

#[test]
fn moving_strips_keep_their_own_levels_and_vacated_slots_disappear() {
    let mut doc = song();
    for _ in 2..=12 {
        edit(&mut doc, "track add", &["extra"]);
    }
    for _ in 1..=3 {
        edit(&mut doc, "return add", &["room"]);
    }
    edit(&mut doc, "send set", &["t1", "r1", "-6"]);
    let bank = MeterBank::default();
    let mut frame = MeterFrame::default();
    let mut mixer = Mixer::live(doc.project(), SAMPLE_RATE);
    mixer.keyboard(doc.project().tracks()[0].key(), 60, 100);
    mixer.keyboard(doc.project().tracks()[11].key(), 60, 60);
    mixer.process(&mut [0.0; 2048]);
    mixer.publish_meters(&bank, 1024);
    compare_paths(&bank, &mut frame);
    let reading = bank.read();
    assert!(frame.level("r1")[0] > 0.0);
    assert_ne!(
        frame.level("t1").map(f32::to_bits),
        frame.level("r1").map(f32::to_bits)
    );
    assert_eq!(reading.strips[0].id, "t1");
    assert_eq!(reading.strips[11].id, "t12");
    assert_eq!(reading.strips[14].id, "r3");
    let peak = reading.strips[11].left;
    assert!(peak > 0.0);
    let before = doc.project().clone();
    edit(&mut doc, "track remove", &["t1"]);
    let pool = AudioPool::default();
    for change in live_changes(&before, doc.project(), SAMPLE_RATE, (&pool, &pool)) {
        let _retired = mixer.change(change, 0, |_| 0.0);
    }
    mixer.publish_meters(&bank, 0);
    compare_paths(&bank, &mut frame);
    assert_eq!(frame.level("t1").map(f32::to_bits), [0; 2]);
    let reading = bank.read();
    assert_eq!(reading.strips.len(), 14);
    assert_eq!(reading.strips[0].id, "t2");
    assert_eq!(reading.strips[0].left.to_bits(), 0);
    assert_eq!(reading.strips[10].id, "t12");
    assert_eq!(reading.strips[10].left.to_bits(), peak.to_bits());
    assert_eq!(reading.strips[13].id, "r3");
}

#[test]
fn return_render_is_the_wet_share_without_the_master() {
    let mut doc = song();
    edit(&mut doc, "master limiter", &["off"]);
    let dry = render(doc.project(), Some(0.0));
    edit(&mut doc, "return add", &["drive", "--effect", "drive"]);
    edit(&mut doc, "return effect set", &["r1", "drive1.amount", "1"]);
    edit(&mut doc, "send set", &["t1", "r1", "-6"]);
    let full = render(doc.project(), Some(0.0));
    edit(&mut doc, "master volume", &["-12"]);
    edit(&mut doc, "master limiter", &["on"]);
    let mut wet = Render::return_range(
        doc.project(),
        "r1",
        Ticks::ZERO,
        None,
        Some(0.0),
        SAMPLE_RATE,
    )
    .unwrap();
    let mut samples = vec![0.0; full.len()];
    assert_eq!(wet.read(&mut samples) * 2, full.len());
    assert!(samples.iter().any(|sample| sample.abs() > 0.01));
    for ((wet, full), dry) in samples.iter().zip(full).zip(dry) {
        assert!((wet - (full - dry)).abs() < 1e-6);
    }
}

fn render_live_note(project: &Project, frames: usize) -> (MeterBank, MeterFrame) {
    let bank = MeterBank::default();
    let mut frame = MeterFrame::default();
    let mut mixer = Mixer::live(project, SAMPLE_RATE);
    mixer.keyboard(project.tracks()[0].key(), 60, 127);
    let mut audio = vec![0.0_f32; frames * 2];
    mixer.process(&mut audio);
    mixer.publish_meters(&bank, frames);
    compare_paths(&bank, &mut frame);
    (bank, frame)
}

#[test]
fn track_stage_peaks_and_compressor_reduction_follow_eq_makeup_and_bypass() {
    let mut doc = Document::new(Project::new("stages"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "track volume", &["t1", "-6"]);
    edit(&mut doc, "track insert add", &["t1", "eq"]);
    edit(&mut doc, "track insert add", &["t1", "compressor"]);
    // Cut across the full spectrum (-12 dB low shelf + -12 dB high shelf meeting at 2 kHz)
    // so EQ output drops clearly below chain input regardless of harmonic content.
    for (band, shape) in [("1", "low_shelf"), ("8", "high_shelf")] {
        edit(
            &mut doc,
            "track insert eq",
            &[
                "t1",
                "i1",
                band,
                "--shape",
                shape,
                "--frequency-hz",
                "2000",
                "--gain-db",
                "-12",
            ],
        );
    }
    // Aggressive compressor with 6 dB makeup so post-compressor peak rises while reduction_db stays pre-makeup.
    edit(
        &mut doc,
        "track insert compressor",
        &[
            "t1",
            "i2",
            "--threshold-db",
            "-30",
            "--ratio",
            "8",
            "--attack-ms",
            "0.5",
            "--release-ms",
            "50",
            "--makeup-db",
            "6",
        ],
    );

    let bank = MeterBank::default();
    let mut frame = MeterFrame::default();
    let mut mixer = Mixer::live(doc.project(), SAMPLE_RATE);
    mixer.keyboard(doc.project().tracks()[0].key(), 60, 127);
    let mut audio = vec![0.0_f32; 8192];
    mixer.process(&mut audio);
    mixer.publish_meters(&bank, audio.len() / 2);
    compare_paths(&bank, &mut frame);

    let chain_in = frame.chain_input("t1")[0];
    let post_eq = frame.stage_level("t1", "i1")[0];
    let post_comp = frame.stage_level("t1", "i2")[0];
    assert!(chain_in > 0.01);
    assert!(post_eq > 0.0 && post_eq < chain_in * 0.9);
    assert_eq!(frame.stage_reduction("t1", "i1"), None);
    let gr = frame
        .stage_reduction("t1", "i2")
        .expect("compressor stage publishes reduction_db");
    assert!(gr < -1.0, "expected real gain reduction, got {gr}");
    assert!(frame.visible_stage_reduction("t1", "i2").is_some());
    assert!(post_comp > 0.0);

    // Compare against 0 dB makeup: reduction_db must be identical (pre-makeup), while post-stage peak drops.
    let mut no_makeup_doc = Document::new(doc.project().clone());
    edit(
        &mut no_makeup_doc,
        "track insert compressor",
        &["t1", "i2", "--makeup-db", "0"],
    );
    let (_, frame2) = render_live_note(no_makeup_doc.project(), 4096);
    let gr_no_makeup = frame2.stage_reduction("t1", "i2").unwrap();
    assert!((gr - gr_no_makeup).abs() < 1e-4);
    assert!(post_comp > frame2.stage_level("t1", "i2")[0] * 1.5);

    // Bypass both EQ and compressor live: compressor GR must immediately return to 0.0 (not stay frozen).
    let before = doc.project().clone();
    edit(&mut doc, "track insert bypass", &["t1", "i1", "on"]);
    edit(&mut doc, "track insert bypass", &["t1", "i2", "on"]);
    let pool = AudioPool::default();
    for change in live_changes(&before, doc.project(), SAMPLE_RATE, (&pool, &pool)) {
        let _retired = mixer.change(change, 0, |_| 0.0);
    }
    mixer.process(&mut audio);
    mixer.publish_meters(&bank, audio.len() / 2);
    compare_paths(&bank, &mut frame);
    assert_eq!(frame.stage_reduction("t1", "i2"), Some(0.0));
    assert_eq!(frame.visible_stage_reduction("t1", "i2"), None);

    // Fresh mixer with bypassed inserts so previous peak decay doesn't mask exact equality.
    let (_, bypassed_frame) = render_live_note(doc.project(), 4096);
    assert_eq!(
        bypassed_frame.stage_level("t1", "i1").map(f32::to_bits),
        bypassed_frame.chain_input("t1").map(f32::to_bits)
    );
    assert_eq!(
        bypassed_frame.stage_level("t1", "i2").map(f32::to_bits),
        bypassed_frame.chain_input("t1").map(f32::to_bits)
    );
    assert_eq!(bypassed_frame.stage_reduction("t1", "i2"), Some(0.0));
}

#[test]
fn return_and_master_stages_report_peaks_reduction_and_bypass() {
    let mut doc = Document::new(Project::new("bus-stages"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "return add", &["bus"]);
    edit(&mut doc, "return effect add", &["r1", "eq"]);
    edit(&mut doc, "return effect add", &["r1", "compressor"]);
    edit(
        &mut doc,
        "return effect set",
        &["r1", "eq1.mid_gain", "-12"],
    );
    edit(
        &mut doc,
        "return effect set",
        &["r1", "compressor1.threshold", "-30"],
    );
    edit(
        &mut doc,
        "return effect set",
        &["r1", "compressor1.ratio", "8"],
    );
    edit(
        &mut doc,
        "return effect set",
        &["r1", "compressor1.attack", "0.5"],
    );
    edit(&mut doc, "send set", &["t1", "r1", "0"]);

    edit(&mut doc, "master effect add", &["eq"]);
    edit(&mut doc, "master effect add", &["compressor"]);
    edit(&mut doc, "master effect set", &["eq1.low_gain", "-12"]);
    edit(
        &mut doc,
        "master effect set",
        &["compressor1.threshold", "-30"],
    );
    edit(&mut doc, "master effect set", &["compressor1.ratio", "8"]);
    edit(
        &mut doc,
        "master effect set",
        &["compressor1.attack", "0.5"],
    );

    let bank = MeterBank::default();
    let mut frame = MeterFrame::default();
    let mut mixer = Mixer::live(doc.project(), SAMPLE_RATE);
    mixer.keyboard(doc.project().tracks()[0].key(), 60, 127);
    let mut audio = vec![0.0_f32; 8192];
    mixer.process(&mut audio);
    mixer.publish_meters(&bank, audio.len() / 2);
    compare_paths(&bank, &mut frame);

    assert!(frame.chain_input("r1")[0] > 0.01);
    assert!(frame.stage_level("r1", "eq1")[0] > 0.0);
    assert_eq!(frame.stage_reduction("r1", "eq1"), None);
    let ret_gr = frame
        .stage_reduction("r1", "compressor1")
        .expect("return compressor reduction");
    assert!(ret_gr < -1.0, "expected return compression, got {ret_gr}");

    assert!(frame.chain_input("master")[0] > 0.01);
    assert!(frame.stage_level("master", "eq1")[0] > 0.0);
    assert_eq!(frame.stage_reduction("master", "eq1"), None);
    let master_gr = frame
        .stage_reduction("master", "compressor1")
        .expect("master compressor reduction");
    assert!(
        master_gr < -1.0,
        "expected master compression, got {master_gr}"
    );

    // Bypass return and master effects: stages remain listed with pass-through peaks and 0 dB reduction.
    edit(&mut doc, "return effect bypass", &["r1", "eq1", "on"]);
    edit(
        &mut doc,
        "return effect bypass",
        &["r1", "compressor1", "on"],
    );
    edit(&mut doc, "master effect bypass", &["eq1", "on"]);
    edit(&mut doc, "master effect bypass", &["compressor1", "on"]);
    let mut mixer = Mixer::live(doc.project(), SAMPLE_RATE);
    mixer.keyboard(doc.project().tracks()[0].key(), 60, 127);
    mixer.process(&mut audio);
    mixer.publish_meters(&bank, audio.len() / 2);
    compare_paths(&bank, &mut frame);

    assert_eq!(
        frame.stage_level("r1", "eq1").map(f32::to_bits),
        frame.chain_input("r1").map(f32::to_bits)
    );
    assert_eq!(
        frame.stage_level("r1", "compressor1").map(f32::to_bits),
        frame.chain_input("r1").map(f32::to_bits)
    );
    assert_eq!(frame.stage_reduction("r1", "compressor1"), Some(0.0));
    assert_eq!(
        frame.stage_level("master", "eq1").map(f32::to_bits),
        frame.chain_input("master").map(f32::to_bits)
    );
    assert_eq!(
        frame.stage_level("master", "compressor1").map(f32::to_bits),
        frame.chain_input("master").map(f32::to_bits)
    );
    assert_eq!(frame.stage_reduction("master", "compressor1"), Some(0.0));
}

#[test]
fn meter_frame_set_stages_and_stage_slot_cap() {
    let mut frame = MeterFrame::default();
    frame.set_levels([("t1", [0.5, 0.25])], [0.8, 0.8], -1.2);
    frame.set_stages(
        [("t1", [0.7, 0.6]), ("master", [0.9, 0.85])],
        [
            ("t1", "i1", [0.6, 0.5], None),
            ("t1", "i2", [0.4, 0.3], Some(-3.5)),
            ("master", "compressor1", [0.85, 0.8], Some(-2.0)),
        ],
    );
    assert_eq!(frame.chain_input("t1"), [0.7, 0.6]);
    assert_eq!(frame.chain_input("master"), [0.9, 0.85]);
    assert_eq!(frame.stage_level("t1", "i1"), [0.6, 0.5]);
    assert_eq!(frame.stage_reduction("t1", "i1"), None);
    assert_eq!(frame.stage_reduction("t1", "i2"), Some(-3.5));
    assert_eq!(
        frame.visible_stage_reduction("master", "compressor1"),
        Some(-2.0)
    );
    assert_eq!(frame.stages_for("t1").count(), 2);

    // Calling set_levels clears stage data.
    frame.set_levels([("t1", [0.0; 2])], [0.0; 2], 0.0);
    assert_eq!(frame.chain_input("t1"), [0.0; 2]);
    assert_eq!(frame.stages_for("t1").count(), 0);
    assert!(!frame.active());

    // Passing more than METER_STAGE_SLOTS caps safely without panicking.
    let overflow: Vec<_> = (0..=METER_STAGE_SLOTS + 16)
        .map(|i| ("t1", format!("i{}", i + 1)))
        .collect();
    frame.set_stages(
        [],
        overflow
            .iter()
            .map(|(strip, id)| (*strip, id.as_str(), [0.25, 0.25], None)),
    );
    assert_eq!(frame.stages_for("t1").count(), METER_STAGE_SLOTS);
}

fn band_db(reading: &ff_dsp::SpectrumReading, hz: f64) -> f64 {
    reading
        .bands
        .iter()
        .find(|band| (band.hz - hz).abs() < 1e-6)
        .and_then(|band| band.level_db)
        .unwrap_or(-120.0)
}

#[test]
fn watched_eq_spectrum_tap_tracks_post_eq_changes_and_clears_cleanly() {
    let mut doc = Document::new(Project::new("eq-tap"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "track insert add", &["t1", "eq"]);
    edit(&mut doc, "track insert add", &["t1", "compressor"]);

    let tap = EqSpectrumTap::default();
    let mut analyzer = LiveSpectrum::new(SAMPLE_RATE);
    let mut mixer = Mixer::live(doc.project(), SAMPLE_RATE);
    mixer.keyboard(doc.project().tracks()[0].key(), 60, 127);

    // Idle / unwatched: produces no samples.
    let mut audio = vec![0.0_f32; LIVE_SPECTRUM_WINDOW * 2];
    mixer.sync_eq_tap(&tap);
    mixer.process(&mut audio);
    mixer.publish_eq_tap(&tap, LIVE_SPECTRUM_WINDOW);
    assert!(analyzer.read(&tap).is_none());

    // Watching a non-EQ insert (compressor i2) yields no EQ samples.
    assert!(tap.watch("t1", "i2"));
    mixer.sync_eq_tap(&tap);
    mixer.process(&mut audio);
    mixer.publish_eq_tap(&tap, LIVE_SPECTRUM_WINDOW);
    assert!(analyzer.read(&tap).is_none());

    // Watch the flat EQ (t1, i1): captures 31-band non-silent spectrum.
    assert!(tap.watch("t1", "i1"));
    assert_eq!(tap.target(), Some(("t1".into(), "i1".into())));
    let mut mixer = Mixer::live(doc.project(), SAMPLE_RATE);
    mixer.keyboard(doc.project().tracks()[0].key(), 60, 127);
    mixer.sync_eq_tap(&tap);
    mixer.process(&mut audio);
    mixer.publish_eq_tap(&tap, LIVE_SPECTRUM_WINDOW);
    let flat = analyzer
        .read(&tap)
        .expect("watched EQ produces live spectrum");
    assert_eq!(flat.bands.len(), 31);
    assert!(!flat.silent);
    let flat_high = band_db(&flat, 4_000.0);

    // Re-selecting the already watched EQ is idempotent and does not discard buffered samples.
    assert!(tap.watch("t1", "i1"));
    assert!(analyzer.read(&tap).is_some_and(|reading| !reading.silent));

    // Apply a steep low-pass at 400 Hz on i1 and verify high bands drop dramatically post-EQ.
    let before = doc.project().clone();
    edit(
        &mut doc,
        "track insert eq",
        &[
            "t1",
            "i1",
            "8",
            "--shape",
            "low_pass",
            "--frequency-hz",
            "400",
            "--slope",
            "24",
        ],
    );
    let pool = AudioPool::default();
    for change in live_changes(&before, doc.project(), SAMPLE_RATE, (&pool, &pool)) {
        let _retired = mixer.change(change, 0, |_| 0.0);
    }
    // Re-trigger a fresh note and process two windows so the ring holds post-LPF audio.
    mixer.keyboard(doc.project().tracks()[0].key(), 60, 127);
    mixer.sync_eq_tap(&tap);
    mixer.process(&mut audio);
    mixer.publish_eq_tap(&tap, LIVE_SPECTRUM_WINDOW);
    let filtered = analyzer
        .read(&tap)
        .expect("filtered EQ produces live spectrum");
    assert!(!filtered.silent);
    let filtered_high = band_db(&filtered, 4_000.0);
    assert!(
        filtered_high < flat_high - 12.0,
        "expected 4 kHz band to drop after 400 Hz low-pass: flat={flat_high:.1}, filtered={filtered_high:.1}"
    );

    // Switching to another target immediately invalidates stale samples before the next buffer.
    assert!(tap.watch("t2", "i99"));
    assert!(analyzer.read(&tap).is_none());

    // Clearing the watch immediately clears target and spectrum.
    tap.clear();
    assert_eq!(tap.target(), None);
    assert!(analyzer.read(&tap).is_none());
}
