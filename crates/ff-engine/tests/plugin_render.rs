//! Saved instruments through the same WAV and measurement queries used by clients.
#![forbid(unsafe_code)]

#[path = "support/plugin.rs"]
mod plugin;

use std::{
    fs,
    path::Path,
    sync::{atomic::Ordering, mpsc},
    thread,
    time::{Duration, Instant},
};

use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{Measurement, Render};
use ff_engine::{media, query};
use plugin::in_fixture;
use serde_json::{Value, json};
use tempfile::tempdir;

fn fixture(dir: &Path) -> (Project, Value) {
    let wire =
        serde_json::from_str(include_str!("fixtures/plugin-track.ffp")).expect("fixture JSON");
    (load(dir, &wire), wire)
}

fn load(dir: &Path, wire: &Value) -> Project {
    let path = dir.join("song.ffp");
    fs::write(&path, wire.to_string()).expect("write test project");
    Project::load(&path).expect("valid v2 fixture")
}

fn command(name: &str, args: &[&str]) -> Command {
    Command::parse_text(name, args).expect("valid test command")
}

fn execute(project: &Project, name: &str, args: &[&str]) -> anyhow::Result<Value> {
    query::execute(project, None, 0, &command(name, args))
}

#[test]
fn missing_instrument_names_the_track_and_does_not_replace_the_wav() {
    if !in_fixture("missing_instrument_names_the_track_and_does_not_replace_the_wav") {
        return;
    }
    let dir = tempdir().unwrap();
    let (project, mut wire) = fixture(dir.path());
    assert_eq!(
        execute(&project, "state", &[]).unwrap()["tracks"][1]["patch"]["clap_id"],
        "ff.fixture.missing"
    );
    // Replace the other sound with a native patch, and make the missing instrument audible.
    wire["tracks"][0]["patch"] = json!("factory:lead");
    wire["tracks"][1]["muted"] = json!(false);
    let project = load(dir.path(), &wire);
    assert!(execute(&project, "measure", &["--track", "t1"]).is_ok());
    let destination = dir.path().join("keep.wav");
    fs::write(&destination, b"keep me").unwrap();
    let result = execute(&project, "render", &[destination.to_str().unwrap()]);
    let Err(error) = result else {
        panic!("render of missing CLAP instrument succeeded")
    };
    assert!(format!("{error:#}").contains("t2: CLAP instrument \"ff.fixture.missing\""));
    assert_eq!(fs::read(&destination).unwrap(), b"keep me");
    assert!(execute(&project, "measure", &[]).is_err());
}

fn name(path: &Path) -> &str {
    path.to_str().expect("UTF-8 temporary path")
}

fn wav(project: &Project, path: &Path, rate: u32, extra: &[&str]) -> ff_dsp::Pcm {
    let rate = rate.to_string();
    let mut args = vec![name(path), "--bits", "32f", "--rate", &rate];
    args.extend_from_slice(extra);
    execute(project, "render", &args).expect("render saved instrument to WAV");
    media::decode(path).expect("read rendered WAV")
}

fn report(project: &Project, args: &[&str]) -> Measurement {
    serde_json::from_value(execute(project, "measure", args).expect("measure saved instrument"))
        .expect("project measurement")
}

fn expected(rate: u32, second: bool) -> Vec<[f32; 2]> {
    let tick = if rate == 48_000 { 16 } else { 32 };
    let mut frames = vec![[0.0; 2]; 12 * tick + rate as usize / 1000];
    for start in [0, 6 * tick] {
        frames[start + 3 * tick..start + 4 * tick].fill([32.0 / 127.0; 2]);
        frames[start + 4 * tick..start + 6 * tick].fill([64.0 / 127.0; 2]);
        frames[start + 6 * tick..start + 6 * tick + 3].fill([1.0 / 128.0; 2]);
    }
    if second {
        let gain = 10.0_f32.powf(-6.0 / 20.0) * std::f32::consts::SQRT_2;
        for frame in &mut frames[4 * tick..5 * tick] {
            frame[1] += (16.0 / 127.0) * gain;
        }
        for frame in &mut frames[5 * tick..5 * tick + 3] {
            frame[1] += (1.0 / 128.0) * gain;
        }
    }
    frames
}

fn same_audio(actual: &[[f32; 2]], expected: &[[f32; 2]]) {
    assert_eq!(actual.len(), expected.len());
    assert_eq!(
        actual
            .iter()
            .zip(expected)
            .position(|(a, b)| a.map(f32::to_bits) != b.map(f32::to_bits)),
        None
    );
}

fn same_levels(a: &Measurement, b: &Measurement) {
    assert!((a.duration_s - b.duration_s).abs() < 1e-12);
    assert!(
        (a.peak_dbfs.expect("audible peak") - b.peak_dbfs.expect("audible peak")).abs() < 1e-12
    );
    assert!((a.rms_dbfs.expect("audible RMS") - b.rms_dbfs.expect("audible RMS")).abs() < 1e-12);
    assert_eq!(a.true_peak_dbtp, b.true_peak_dbtp);
    assert_eq!(a.plr_db, b.plr_db);
    assert_eq!(a.phase_correlation, b.phase_correlation);
    assert_eq!(a.low_phase_correlation, b.low_phase_correlation);
    assert_eq!(a.low_mono_loss_db, b.low_mono_loss_db);
    assert_eq!(a.small_speaker, b.small_speaker);
}

#[test]
fn gated_instruments_follow_the_sample_timeline_and_strip() {
    if !in_fixture("gated_instruments_follow_the_sample_timeline_and_strip") {
        return;
    }
    let dir = tempdir().unwrap();
    let (one, mut wire) = fixture(dir.path());
    let path = dir.path().join("render.wav");
    let tail = &["--tail", "0.001"];
    let first = wav(&one, &path, 48_000, tail);
    same_audio(&first.frames, &expected(48_000, false));
    same_levels(
        &report(&one, &["--track", "t1", "--tail", "0.001"]),
        &ff_dsp::measure(first.frames.as_flattened(), 48_000),
    );
    assert_eq!(ff_clap::fixture_instances(), (2, 2));
    let listen = dir.path().join("listen.wav");
    let reply = execute(
        &one,
        "listen",
        &["--out", name(&listen), "--track", "t1", "--tail", "0.001"],
    )
    .unwrap();
    let reference = expected(48_000, false);
    let audio = media::decode(&listen).unwrap();
    assert_eq!(audio.frames.len(), reference.len());
    assert!(
        audio
            .frames
            .iter()
            .zip(reference)
            .all(|(actual, expected)| {
                (actual[0] - expected[0]).abs() <= 0.5 / 32768.0
                    && (actual[1] - expected[1]).abs() <= 0.5 / 32768.0
            })
    );
    assert_eq!(reply["scope"], "t1");
    assert_eq!(ff_clap::fixture_instances(), (3, 3));
    assert!(execute(&one, "measure", &["--track", "t2"]).is_err());

    wire["tracks"][1]["patch"] = json!({"clap_id":"ff.fixture"});
    wire["tracks"][1]["muted"] = json!(false);
    let both = load(dir.path(), &wire);
    for rate in [48_000, 96_000] {
        let pcm = wav(&both, &path, rate, tail);
        same_audio(&pcm.frames, &expected(rate, true));
        let measured = ff_dsp::measure(pcm.frames.as_flattened(), rate);
        if rate == 48_000 {
            same_levels(&report(&both, tail), &measured);
        } else {
            same_levels(
                &Render::range(&both, Ticks::ZERO, None, Some(0.001), rate)
                    .prepare_plugins()
                    .unwrap()
                    .try_measure()
                    .unwrap(),
                &measured,
            );
            let scoped = Render::track_range(&both, "t1", Ticks::ZERO, None, Some(0.001), rate)
                .unwrap()
                .prepare_plugins()
                .unwrap()
                .try_measure()
                .unwrap();
            same_levels(
                &scoped,
                &ff_dsp::measure(expected(rate, false).as_flattened(), rate),
            );
        }
        let decoded: Measurement =
            serde_json::from_value(execute(&both, "audio measure", &[name(&path)]).unwrap())
                .unwrap();
        same_levels(&decoded, &measured);
    }
}

#[test]
fn limiter_lookahead_does_not_shift_the_plugin_pulse() {
    if !in_fixture("limiter_lookahead_does_not_shift_the_plugin_pulse") {
        return;
    }
    let dir = tempdir().unwrap();
    let (_, mut wire) = fixture(dir.path());
    wire["master"] = json!({"limiter":true,"volume_db":6});
    wire["tracks"][0]["volume_db"] = json!(6);
    let project = load(dir.path(), &wire);
    let pcm = wav(&project, &dir.path().join("render.wav"), 48_000, &[]);
    assert_eq!(pcm.frames.len(), 4995);
    let audible = |frame: &[f32; 2]| frame[0].abs() > 1e-5;
    assert_eq!(pcm.frames.iter().position(audible), Some(48));
    assert_eq!(pcm.frames.iter().rposition(audible), Some(194));
    let measured = report(&project, &[]);
    assert!(measured.limiter_reduction_db < -1.0);
    let peak = measured.true_peak_dbtp.unwrap();
    assert!((-1.5..=-1.0).contains(&peak), "{peak} dBTP");
    same_levels(
        &measured,
        &ff_dsp::measure(pcm.frames.as_flattened(), 48_000),
    );
}

#[test]
fn retrigger_on_a_half_frame_uses_the_same_tick_for_both_edges() {
    if !in_fixture("retrigger_on_a_half_frame_uses_the_same_tick_for_both_edges") {
        return;
    }
    let dir = tempdir().unwrap();
    let (_, mut wire) = fixture(dir.path());
    let beat = |ticks: u32| f64::from(ticks) / 960.0;
    wire["tempo"] = json!(128);
    let clip = &mut wire["tracks"][0]["clips"][0];
    clip["length"] = json!(beat(46));
    clip["loops"] = json!(1);
    clip["notes"][0]["start"] = json!(beat(2));
    clip["notes"][0]["length"] = json!(beat(22));
    clip["notes"][1]["start"] = json!(beat(24));
    clip["notes"][1]["length"] = json!(beat(22));
    let project = load(dir.path(), &wire);
    let pcm = wav(
        &project,
        &dir.path().join("render.wav"),
        48_000,
        &["--tail", "0"],
    );
    same_audio(
        &pcm.frames[562..564],
        &[[32.0 / 127.0; 2], [64.0 / 127.0; 2]],
    );
}

#[test]
fn automatic_tail_keeps_a_delayed_release() {
    if !in_fixture("automatic_tail_keeps_a_delayed_release") {
        return;
    }
    let dir = tempdir().unwrap();
    let (_, mut wire) = fixture(dir.path());
    for key in [125, 126] {
        wire["tracks"][0]["clips"][0]["notes"][1]["pitch"] = json!(key);
        let project = load(dir.path(), &wire);
        let pcm = wav(&project, &dir.path().join("render.wav"), 48_000, &[]);
        same_audio(&pcm.frames[6192..6195], &[[1.0 / 128.0; 2]; 3]);
        same_levels(
            &report(&project, &[]),
            &ff_dsp::measure(pcm.frames.as_flattened(), 48_000),
        );
    }
    wire["tracks"][0]["clips"][0]["notes"][1]["pitch"] = json!(124);
    let silent = wav(
        &load(dir.path(), &wire),
        &dir.path().join("render.wav"),
        48_000,
        &[],
    );
    assert!((6195..11_060).contains(&silent.frames.len()));
}

#[test]
fn callback_requested_at_start_runs_before_first_read() {
    if !in_fixture("callback_requested_at_start_runs_before_first_read") {
        return;
    }
    let instrument = ff_clap::prepare_instrument("ff.fixture", 48_000).unwrap();
    let deadline = Instant::now() + Duration::from_secs(1);
    while ff_clap::FIXTURE_CALLBACKS.load(Ordering::Relaxed) == 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(ff_clap::FIXTURE_CALLBACKS.load(Ordering::Relaxed), 1);
    drop(instrument);
}

#[test]
fn shutdown_waits_for_an_active_render_to_destroy_its_plugin() {
    if !in_fixture("shutdown_waits_for_an_active_render_to_destroy_its_plugin") {
        return;
    }
    let dir = tempdir().unwrap();
    let (song, _) = fixture(dir.path());
    let render = Render::range(&song, Ticks::ZERO, None, None, 48_000)
        .prepare_plugins()
        .unwrap();
    let (done, wait) = mpsc::channel();
    let worker = thread::spawn(move || {
        ff_clap::shutdown();
        done.send(ff_clap::fixture_instances()).unwrap();
    });
    let early = wait.recv_timeout(Duration::from_millis(50));
    drop(render);
    assert_eq!(early, Err(mpsc::RecvTimeoutError::Timeout));
    assert_eq!(wait.recv_timeout(Duration::from_secs(2)).unwrap(), (1, 1));
    worker.join().unwrap();
}

#[test]
fn quiet_stop_does_not_process_a_later_muted_detector_note() {
    if !in_fixture("quiet_stop_does_not_process_a_later_muted_detector_note") {
        return;
    }
    let dir = tempdir().unwrap();
    let (_, mut wire) = fixture(dir.path());
    let detector = &mut wire["tracks"][1];
    detector["patch"] = json!({"clap_id":"ff.fixture"});
    detector["clips"][0]["length"] = json!(320.0 / 960.0);
    detector["clips"][0]["notes"][0]["start"] = json!(313.0 / 960.0);
    detector["clips"][0]["notes"][0]["pitch"] = json!(127);
    let mut doc = Document::new(load(dir.path(), &wire));
    doc.execute(command("track insert add", &["t1", "compressor"]))
        .unwrap();
    doc.execute(command(
        "track insert compressor",
        &["t1", "i1", "--detector", "t2"],
    ))
    .unwrap();
    let measurement = report(doc.project(), &["--track", "t1"]);
    assert!((measurement.duration_s - 4995.0 / 48_000.0).abs() < 1e-12);
}

#[test]
fn transport_reaches_the_second_bar() {
    if !in_fixture("transport_reaches_the_second_bar") {
        return;
    }
    let dir = tempdir().unwrap();
    let (project, _) = fixture(dir.path());
    let mut doc = Document::new(project);
    doc.execute(command("clip move", &["c1", "4"])).unwrap();
    let pcm = wav(
        doc.project(),
        &dir.path().join("render.wav"),
        48_000,
        &["--from", "4", "--tail", "0.001"],
    );
    same_audio(&pcm.frames, &expected(48_000, false));
}

#[test]
fn ranges_flush_release_without_moving_the_pulse() {
    if !in_fixture("ranges_flush_release_without_moving_the_pulse") {
        return;
    }
    let dir = tempdir().unwrap();
    let (project, _) = fixture(dir.path());
    let path = dir.path().join("render.wav");
    // Start at the first on, cut the retrigger while held, and retain its release.
    let partial = [
        "--from",
        "0.003125",
        "--to",
        "0.005208333333333333",
        "--tail",
        "0.001",
    ];
    let pcm = wav(&project, &path, 48_000, &partial);
    let mut expected_partial = expected(48_000, false)[48..128].to_vec();
    expected_partial[32..].fill([0.0; 2]);
    expected_partial[32..35].fill([1.0 / 128.0; 2]);
    same_audio(&pcm.frames, &expected_partial);
    same_levels(
        &report(&project, &partial),
        &ff_dsp::measure(pcm.frames.as_flattened(), 48_000),
    );
    let auto = wav(&project, &path, 48_000, &[]);
    assert_eq!(auto.frames.len(), 192 + 3 + 4800);
    assert_ne!(auto.frames[194].map(f32::to_bits), [0; 2]);
    assert_eq!(auto.frames[195].map(f32::to_bits), [0; 2]);

    // Render a native audio clip with the same reference pulse through the same mixer.
    let reference = dir.path().join("reference.wav");
    let mut writer = hound::WavWriter::create(
        &reference,
        hound::WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .unwrap();
    // Pad the reference so the native clip's edge fades are outside the pulse.
    for frame in [[0.0; 2]; 64]
        .into_iter()
        .chain(expected(48_000, false))
        .chain([[0.0; 2]; 64])
    {
        for sample in frame {
            writer.write_sample(sample).unwrap();
        }
    }
    writer.finalize().unwrap();
    let mut native = Document::new(Project::new("reference"));
    native.execute(command("tempo set", &["187.5"])).unwrap();
    native.execute(command("master limiter", &["off"])).unwrap();
    let mut import = command("audio import", &[name(&reference)]);
    media::prepare_for_project(&mut import, Some(dir.path()), native.project()).unwrap();
    native.execute(import).unwrap();
    let song = dir.path().join("native.ffp");
    native.project().save(&song).unwrap();
    let rendered = dir.path().join("native.wav");
    query::execute(
        native.project(),
        Some(&song),
        0,
        &command("render", &[name(&rendered), "--bits", "32f", "--tail", "0"]),
    )
    .unwrap();
    same_audio(
        &media::decode(&rendered).unwrap().frames[64..304],
        &auto.frames[..240],
    );
}

#[test]
fn scoped_instances_are_independent_and_destroyed_on_failure() {
    if !in_fixture("scoped_instances_are_independent_and_destroyed_on_failure") {
        return;
    }
    let dir = tempdir().unwrap();
    let (one, mut wire) = fixture(dir.path());
    let path = dir.path().join("render.wav");
    // Interleave reads from independent instances, then drop one while it still holds a note.
    let make = || {
        Render::range(&one, Ticks::ZERO, None, Some(0.001), 48_000)
            .prepare_plugins()
            .expect("new instrument")
    };
    let (mut a, mut b) = (make(), make());
    assert_eq!(ff_clap::fixture_instances(), (2, 0));
    let (mut out_a, mut out_b) = ([[0.0; 2]; 70], [[0.0; 2]; 70]);
    for (render, samples) in [(&mut a, &mut out_a), (&mut b, &mut out_b)] {
        assert_eq!(
            render.try_read(samples[..50].as_flattened_mut()).unwrap(),
            50
        );
    }
    assert_eq!(a.try_read(out_a[50..].as_flattened_mut()).unwrap(), 20);
    drop(a);
    assert_eq!(ff_clap::fixture_instances(), (2, 1));
    assert_eq!(b.try_read(out_b[50..].as_flattened_mut()).unwrap(), 20);
    same_audio(&out_a, &expected(48_000, false)[..70]);
    same_audio(&out_b, &out_a);
    drop(b);
    assert_eq!(ff_clap::fixture_instances(), (2, 2));

    // A missing, muted instrument still participates when it feeds a detector.
    let mut doc = Document::new(one);
    for (name, args) in [
        ("track insert add", &["t1", "compressor"][..]),
        ("track insert compressor", &["t1", "i1", "--detector", "t2"]),
        ("return add", &["wet", "--effect", "drive"]),
        ("send set", &["t1", "r1", "0"]),
    ] {
        doc.execute(command(name, args)).unwrap();
    }
    for scope in [&[][..], &["--track", "t1"], &["--return", "r1"]] {
        let error = execute(doc.project(), "measure", scope).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("t2: CLAP instrument \"ff.fixture.missing\""),
            "{error:#}"
        );
    }
    assert_eq!(ff_clap::fixture_instances(), (5, 5));

    // Keep the detector muted and confirm its raw source still drives the strip and return.
    let mut routed = execute(doc.project(), "state", &[]).unwrap();
    routed["tracks"][1]["patch"] = json!({"clap_id":"ff.fixture"});
    let mut doc = Document::new(load(dir.path(), &routed));
    doc.execute(command(
        "track insert compressor",
        &[
            "t1",
            "i1",
            "--threshold-db",
            "-60",
            "--ratio",
            "10",
            "--attack-ms",
            "0.1",
        ],
    ))
    .unwrap();
    let track = &["--track", "t1", "--tail", "0.001"];
    let ret = &["--return", "r1", "--tail", "0.001"];
    let compressed = (report(doc.project(), track), report(doc.project(), ret));
    doc.execute(command("track insert bypass", &["t1", "i1", "on"]))
        .unwrap();
    assert!(compressed.0.rms_dbfs.unwrap() < report(doc.project(), track).rms_dbfs.unwrap());
    assert!(compressed.1.rms_dbfs.unwrap() < report(doc.project(), ret).rms_dbfs.unwrap());
    assert_eq!(ff_clap::fixture_instances(), (11, 11));

    // A process error after multiple writer batches destroys the plugin without publishing the WAV.
    wire["tracks"][0]["clips"][0]["notes"][0]["pitch"] = json!(127);
    let mut fails = Document::new(load(dir.path(), &wire));
    fails.execute(command("clip move", &["c1", "1"])).unwrap();
    fs::write(&path, b"keep").unwrap();
    let error = execute(fails.project(), "render", &[name(&path)]).unwrap_err();
    assert!(format!("{error:#}").contains("t1: CLAP instrument \"ff.fixture\""));
    assert_eq!(ff_clap::fixture_instances(), (12, 12));
    assert_eq!(fs::read(path).unwrap(), b"keep");
}
