//! The live and offline paths play the same imported audio.
#![forbid(unsafe_code)]

use std::{fs, path::Path, sync::Arc};

use ff_core::{Command, CommandError, Document, Project};
use ff_dsp::{PitchDetector, SAMPLE_RATE};
use ff_engine::{
    Session,
    audio::AudioOptions,
    live::{LiveEngine, TransportCommand},
    media, query,
};
use serde_json::json;
use tempfile::tempdir;

const BEAT: usize = SAMPLE_RATE as usize / 2;
const LOOKAHEAD: usize = 48;
const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn command(name: &str, args: &[&str]) -> Command {
    Command::parse_text(name, args).expect("valid test command")
}

fn import(doc: &mut Document, dir: &Path, filename: &str, start: &str) {
    let source = format!("{FIXTURES}{filename}");
    let mut cmd = command("audio import", &[&source, "--start", start]);
    media::prepare_for_project(&mut cmd, Some(dir), doc.project()).expect("copy fixture");
    doc.execute(cmd).expect("add audio clip");
}

fn song(path: &Path) -> Document {
    let mut doc = Document::new(Project::new("audio playback"));
    doc.execute(command("master limiter", &["off"]))
        .expect("bypass limiter");
    import(
        &mut doc,
        path.parent().expect("project folder"),
        "tone-stereo.flac",
        "4",
    );
    doc.execute(command("clip loop", &["c1", "2"]))
        .expect("repeat clip");
    doc
}

fn offline(doc: &Document, path: &Path, rate: &str) -> ff_dsp::Pcm {
    let wav = path.with_file_name("out.wav");
    let render = command(
        "render",
        &[
            wav.to_str().expect("file name"),
            "--rate",
            rate,
            "--bits",
            "32f",
            "--tail",
            "0",
        ],
    );
    query::execute(doc.project(), Some(path), 0, &render).expect("render fixture");
    media::decode(&wav).expect("read rendered WAV")
}

fn play(engine: &mut LiveEngine, frames: usize) -> Vec<[f32; 2]> {
    let mut out = vec![[0.0; 2]; frames];
    engine.process(out.as_flattened_mut());
    out
}

fn assert_same_audio(actual: &[[f32; 2]], expected: &[[f32; 2]]) {
    assert_eq!(actual.len(), expected.len());
    let mismatch = actual
        .iter()
        .zip(expected)
        .position(|(a, b)| a.map(f32::to_bits) != b.map(f32::to_bits));
    assert_eq!(mismatch, None, "first frame differing from the render");
}

#[test]
fn an_audio_clips_end_does_not_release_held_notes_in_live_playback() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = Document::new(Project::new("hold with audio"));
    import(&mut doc, dir.path(), "tone-stereo.flac", "0");
    for (name, args) in [
        ("track mute", &["t1", "on"][..]),
        ("track add", &["keys"][..]),
        ("note add", &["t2", "C4", "0", "1"][..]),
        ("automation set", &["t2", "hold", "0", "1"][..]),
        ("automation set", &["t2", "hold", "5", "0"][..]),
    ] {
        doc.execute(command(name, args)).unwrap();
    }
    assert!(doc.project().tracks()[0].clips()[0].end().beats() < 3.0);
    let (mut engine, mut input) =
        LiveEngine::new_with_audio(doc.project(), SAMPLE_RATE, Arc::default(), Some(&path));
    input.transport(TransportCommand::Play);
    play(&mut engine, 4 * BEAT);
    let held = play(&mut engine, 512);
    assert!(held.iter().flatten().any(|sample| sample.abs() > 0.01));
}

#[test]
fn live_plays_and_seeks_two_and_a_half_audio_passes_in_phase_with_the_render() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = song(&path);
    let (mut engine, mut input) =
        LiveEngine::new_with_audio(doc.project(), SAMPLE_RATE, Arc::default(), Some(&path));
    for transformed in [false, true] {
        if transformed {
            doc.execute(command("audio source-tempo", &["c1", "124"]))
                .unwrap();
            doc.execute(command("audio pitch", &["c1", "2"])).unwrap();
            doc.execute(command(
                "audio swing",
                &["c1", "--grid", "1/8", "--amount", "75"],
            ))
            .unwrap();
        }
        doc.execute(command("clip loop", &["c1", "2"])).unwrap();
        let whole = offline(&doc, &path, "48000");
        doc.execute(command("clip span", &["c1", "2.5"])).unwrap();
        let expected = offline(&doc, &path, "48000");
        let start = 4 * BEAT;
        let third = 6 * BEAT;
        let end = third + BEAT / 2;
        assert_eq!(expected.frames.len(), end);
        assert_same_audio(&expected.frames[..third], &whole.frames);
        assert_same_audio(
            &expected.frames[start..start + BEAT],
            &expected.frames[5 * BEAT..third],
        );
        // The third pass restarts at the same source frame, with a declick ramp at its own end.
        let prefix = BEAT / 2 - 64;
        assert_same_audio(
            &expected.frames[third..third + prefix],
            &expected.frames[start..start + prefix],
        );
        assert!(
            expected.frames[third..end]
                .iter()
                .flatten()
                .any(|sample| sample.abs() > 0.1)
        );

        input.update(doc.project());
        input.transport(TransportCommand::Seek("0".parse().unwrap()));
        input.transport(TransportCommand::Play);
        let live = play(&mut engine, end + LOOKAHEAD + 64);
        assert_same_audio(&live[LOOKAHEAD..LOOKAHEAD + end], &expected.frames);
        assert!(
            live[LOOKAHEAD + end..]
                .iter()
                .flatten()
                .all(|sample| sample.abs() < f32::EPSILON)
        );
    }
    let expected = offline(&doc, &path, "48000");

    let target = 4 * BEAT + BEAT / 4;
    input.transport(TransportCommand::Seek("4.25".parse().unwrap()));
    let jump = play(&mut engine, 256 + LOOKAHEAD);
    assert!(jump[LOOKAHEAD][0].abs() < f32::EPSILON);
    let midpoint = expected.frames[target + 32][0];
    assert!(midpoint.abs() > 0.01);
    assert!((jump[LOOKAHEAD + 32][0] - midpoint * 0.5).abs() < f32::EPSILON);
    assert_same_audio(
        &jump[LOOKAHEAD + 64..],
        &expected.frames[target + 64..target + 256],
    );
}

#[test]
fn pitch_shifts_a_tone_in_live_and_offline_without_retiming_it() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let source = dir.path().join("tone.wav");
    let mut wav = hound::WavWriter::create(
        &source,
        hound::WavSpec {
            channels: 1,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .unwrap();
    for frame in 0..48_000_u16 {
        let radians = std::f32::consts::TAU * 220.0 * f32::from(frame) / 48_000.0;
        wav.write_sample(0.5 * radians.sin()).unwrap();
    }
    wav.finalize().unwrap();
    let mut doc = Document::new(Project::new("pitch playback"));
    doc.execute(command("master limiter", &["off"])).unwrap();
    let mut cmd = command("audio import", &[source.to_str().unwrap(), "--start", "2"]);
    media::prepare_for_project(&mut cmd, Some(dir.path()), doc.project()).unwrap();
    doc.execute(cmd).unwrap();
    let original = offline(&doc, &path, "48000");

    doc.execute(command("audio pitch", &["c1", "-2", "--cents", "15"]))
        .unwrap();
    let shifted = offline(&doc, &path, "48000");
    assert_eq!(shifted.frames.len(), original.frames.len());
    let onset = |pcm: &ff_dsp::Pcm| {
        pcm.frames
            .iter()
            .position(|frame| frame[0].abs() > f32::EPSILON)
    };
    assert_eq!(onset(&shifted), onset(&original));
    let detector = PitchDetector::new(SAMPLE_RATE).unwrap();
    let center = 3 * BEAT;
    let mono: Vec<_> = shifted.frames[center..center + detector.window_frames()]
        .iter()
        .map(|frame| frame[0])
        .collect();
    let pitch = detector.estimate(&mono).unwrap().hz;
    let cents = 1200.0 * (pitch / 220.0).log2();
    assert!((cents + 185.0).abs() < 3.0, "measured {cents} cents");

    let (mut engine, mut input) =
        LiveEngine::new_with_audio(doc.project(), SAMPLE_RATE, Arc::default(), Some(&path));
    input.transport(TransportCommand::Play);
    let live = play(&mut engine, shifted.frames.len() + LOOKAHEAD);
    assert_same_audio(&live[LOOKAHEAD..], &shifted.frames);

    doc.execute(command("audio pitch", &["c1", "0"])).unwrap();
    assert_same_audio(&offline(&doc, &path, "48000").frames, &original.frames);
    input.update(doc.project());
    input.transport(TransportCommand::Seek("0".parse().unwrap()));
    let live = play(&mut engine, original.frames.len() + LOOKAHEAD);
    assert_same_audio(&live[LOOKAHEAD..], &original.frames);
}

#[test]
fn imported_loop_follows_the_grid_with_independent_pitch_and_offset_in_live_and_render() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let source = dir.path().join("loop.wav");
    let mut wav = hound::WavWriter::create(
        &source,
        hound::WavSpec {
            channels: 2,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .unwrap();
    let source_beat = 23_040;
    for frame in 0..32 * source_beat {
        let within_beat = frame % source_beat;
        let click = if within_beat < 48 {
            0.85 * (1.0 - f32::from(u16::try_from(within_beat).unwrap()) / 48.0)
        } else {
            0.0
        };
        let phase = f64::from(frame % 1200) * std::f64::consts::TAU * 440.0 / 48_000.0;
        #[expect(clippy::cast_possible_truncation, reason = "fixture is float PCM")]
        let tone = (0.25 * phase.sin()) as f32;
        wav.write_sample(click).unwrap();
        wav.write_sample(tone).unwrap();
    }
    wav.finalize().unwrap();
    let mut doc = Document::new(Project::new("tempo playback"));
    doc.execute(command("master limiter", &["off"])).unwrap();
    doc.execute(command("tempo set", &["125"])).unwrap();
    let mut cmd = command("audio import", &[source.to_str().unwrap()]);
    media::prepare_for_project(&mut cmd, Some(dir.path()), doc.project()).unwrap();
    doc.execute(cmd).unwrap();

    let (mut engine, mut input) =
        LiveEngine::new_with_audio(doc.project(), SAMPLE_RATE, Arc::default(), Some(&path));
    input.transport(TransportCommand::Play);
    for (tempo, bpm, transposed, swung) in [
        ("124", 124.0, false, false),
        ("126", 126.0, false, false),
        ("124", 124.0, true, false),
        ("126", 126.0, true, true),
    ] {
        doc.execute(command("tempo set", &[tempo])).unwrap();
        if transposed {
            doc.execute(command("audio pitch", &["c1", "2"])).unwrap();
            doc.execute(command("audio offset", &["c1", "4.8"]))
                .unwrap();
        }
        if swung {
            doc.execute(command(
                "audio swing",
                &["c1", "--grid", "1/8", "--amount", "100"],
            ))
            .unwrap();
        }
        let rendered = offline(&doc, &path, "48000");
        let end = if transposed { 22 } else { 32 };
        let tolerance = if transposed && !swung { 192 } else { 96 };
        for beat in 1..end {
            let grid = ff_dsp::frames(f64::from(beat) * 60.0 / bpm, SAMPLE_RATE);
            assert!(
                rendered.frames[grid - tolerance..=grid + tolerance]
                    .iter()
                    .any(|frame| frame[0].abs() > 0.2),
                "click at beat {beat} is off-grid at {tempo} BPM (transposed: {transposed})"
            );
        }
        let detector = PitchDetector::new(SAMPLE_RATE).unwrap();
        let mono: Vec<_> = rendered.frames[BEAT..BEAT + detector.window_frames()]
            .iter()
            .map(|frame| frame[1])
            .collect();
        let hz = detector.estimate(&mono).unwrap().hz;
        let expected_hz = if transposed { 493.88 } else { 440.0 };
        assert!(
            (hz - expected_hz).abs() < 0.5,
            "measured {hz} Hz at {tempo} BPM"
        );

        if swung {
            assert_continuous_swing_joins(&rendered.frames, bpm);
        }
        input.update(doc.project());
        input.transport(TransportCommand::Seek("0".parse().unwrap()));
        let mut live = vec![[0.0; 2]; rendered.frames.len() + LOOKAHEAD];
        let count = allocation_counter::measure(|| engine.process(live.as_flattened_mut()));
        assert_eq!(count.count_total, 0, "allocation in tempo edit callback");
        assert_eq!(count.count_current, 0, "free in tempo edit callback");
        assert_same_audio(&live[LOOKAHEAD..], &rendered.frames);
    }
}

fn assert_continuous_swing_joins(frames: &[[f32; 2]], bpm: f64) {
    for beat in [2.0, 2.0 + 2.0 / 3.0, 3.0] {
        let join = ff_dsp::frames(beat * 60.0 / bpm, SAMPLE_RATE);
        let tone = &frames[join - 96..join + 96];
        for half in tone.as_chunks::<96>().0 {
            assert!(
                half.iter().any(|frame| frame[1].abs() > 0.1),
                "gap at beat {beat}"
            );
        }
        assert!(
            tone.windows(2)
                .all(|pair| (pair[1][1] - pair[0][1]).abs() < 0.05),
            "click at beat {beat}"
        );
    }
}

#[test]
fn swing_delays_odd_sixteenths_without_moving_even_clicks_in_live_and_render() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let source = dir.path().join("clicks.wav");
    let mut wav = hound::WavWriter::create(
        &source,
        hound::WavSpec {
            channels: 1,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .unwrap();
    let step = BEAT / 4;
    for frame in 0..16 * step {
        let at = u16::try_from(frame % step).unwrap();
        let click = 0.85 * (1.0 - f32::from(at) / 48.0).max(0.0);
        wav.write_sample(click).unwrap();
    }
    wav.finalize().unwrap();
    let mut doc = Document::new(Project::new("audio swing"));
    doc.execute(command("master limiter", &["off"])).unwrap();
    let mut cmd = command("audio import", &[source.to_str().unwrap()]);
    media::prepare_for_project(&mut cmd, Some(dir.path()), doc.project()).unwrap();
    doc.execute(cmd).unwrap();
    let straight = offline(&doc, &path, "48000");
    let measure = command(
        "measure",
        &["--from", "0.29", "--to", "0.34", "--tail", "0"],
    );
    let peak = |doc: &Document| {
        query::execute(doc.project(), Some(&path), 0, &measure).unwrap()["peak_dbfs"].as_f64()
    };
    assert_eq!(peak(&doc), None, "the first offbeat is outside the window");
    let (mut engine, mut input) =
        LiveEngine::new_with_audio(doc.project(), SAMPLE_RATE, Arc::default(), Some(&path));

    // 75% swing moves the odd slot by one quarter of a grid step.
    doc.execute(command(
        "audio swing",
        &["c1", "--grid", "1/16", "--amount", "75"],
    ))
    .unwrap();
    let swung = offline(&doc, &path, "48000");
    assert_eq!(swung.frames.len(), straight.frames.len());
    assert!(
        peak(&doc).is_some_and(|db| db > -14.0),
        "measure hears the delayed click"
    );
    for slot in 0_usize..16 {
        let grid = slot * step;
        let start = grid.saturating_sub(step / 2);
        // The mixer's clip-edge declick ramp attenuates the first onset.
        let threshold = if slot == 0 { 0.1 } else { 0.2 };
        let onset = |pcm: &ff_dsp::Pcm| {
            pcm.frames[start..grid + step / 2]
                .iter()
                .position(|frame| frame[0].abs() > threshold)
                .expect("each grid step has an audible click")
                + start
        };
        let expected = onset(&straight) + slot % 2 * step / 4;
        let actual = onset(&swung);
        assert!(
            actual.abs_diff(expected) <= 96,
            "slot {slot} onset at {actual}, expected {expected} within 2 ms"
        );
    }

    input.update(doc.project());
    input.transport(TransportCommand::Play);
    let mut live = vec![[0.0; 2]; swung.frames.len() + LOOKAHEAD];
    let count = allocation_counter::measure(|| engine.process(live.as_flattened_mut()));
    assert_eq!(count.count_total, 0, "allocation in swing edit callback");
    assert_eq!(count.count_current, 0, "free in swing edit callback");
    assert_same_audio(&live[LOOKAHEAD..], &swung.frames);

    doc.execute(command(
        "audio swing",
        &["c1", "--grid", "1/16", "--amount", "0"],
    ))
    .unwrap();
    assert_same_audio(&offline(&doc, &path, "48000").frames, &straight.frames);
}

#[test]
fn live_fade_and_pitch_edits_match_the_offline_joint_without_callback_allocation() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = song(&path);
    for (name, args) in [
        ("clip copy", &["c1", "6"][..]),
        ("clip loop", &["c2", "1"]),
        ("audio offset", &["c2", "0.125"]),
    ] {
        doc.execute(command(name, args)).unwrap();
    }
    let (mut engine, mut input) =
        LiveEngine::new_with_audio(doc.project(), SAMPLE_RATE, Arc::default(), Some(&path));
    input.transport(TransportCommand::Play);
    let cursor = 5 * BEAT + BEAT / 2;
    let hard = offline(&doc, &path, "48000");
    drop(play(&mut engine, cursor));
    for (name, args) in [
        ("audio fade", &["c1", "--out", "0.5"][..]),
        ("audio fade", &["c2", "--in", "0.25", "--out", "0.5"]),
        ("audio crossfade", &["c2", "0.5"]),
    ] {
        doc.execute(command(name, args)).unwrap();
    }
    input.update(doc.project());
    let expected = offline(&doc, &path, "48000");
    assert!(
        (hard.frames[6 * BEAT][0] - expected.frames[6 * BEAT][0]).abs() > 0.01,
        "the crossfade changes the joint"
    );
    let mut live = vec![[0.0; 2]; expected.frames.len() - cursor + LOOKAHEAD];
    let count = allocation_counter::measure(|| engine.process(live.as_flattened_mut()));
    assert_eq!(count.count_total, 0, "allocation in crossfade callback");
    assert_eq!(count.count_current, 0, "free in crossfade callback");
    assert_same_audio(&live[LOOKAHEAD..], &expected.frames[cursor..]);

    let before = doc.project().clone();
    doc.execute(command("audio pitch", &["c2", "7"])).unwrap();
    let joint_audio = |project: &Project| json!(project.clip("c2").unwrap().1.audio());
    let mut old = joint_audio(&before);
    old["pitch_cents"] = json!(700);
    assert_eq!(joint_audio(doc.project()), old);
    input.update(doc.project());
    let shifted = offline(&doc, &path, "48000");

    input.transport(TransportCommand::Seek("5.875".parse().unwrap()));
    let seek_frame = 47 * BEAT / 8;
    let mut jump = vec![[0.0; 2]; 256 + LOOKAHEAD];
    let count = allocation_counter::measure(|| engine.process(jump.as_flattened_mut()));
    assert_eq!(count.count_total, 0, "allocation in pitch edit callback");
    assert_eq!(count.count_current, 0, "free in pitch edit callback");
    assert_eq!(jump[LOOKAHEAD], [0.0; 2]);
    assert_same_audio(
        &jump[LOOKAHEAD + 64..],
        &shifted.frames[seek_frame + 64..seek_frame + 256],
    );
    assert_ne!(shifted.frames[6 * BEAT], expected.frames[6 * BEAT]);
}

#[test]
fn live_sampler_plays_the_replacement_on_the_next_note_and_reports_missing_media() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = Document::new(Project::new("sampler playback"));
    for (name, args) in [
        ("master limiter", &["off"][..]),
        ("patch new", &["mypad"]),
        ("block add", &["mypad", "sampler"]),
        ("cable add", &["mypad", "sampler1.out", "out.in"]),
        ("track add", &["lead", "--patch", "mypad"]),
        ("note add", &["t1", "C4", "0", "1"]),
        ("note add", &["t1", "C4", "2", "1"]),
    ] {
        doc.execute(command(name, args)).unwrap();
    }
    let set_sample = |doc: &mut Document, filename: &str| {
        let mut cmd = command(
            "sample set",
            &["mypad", "sampler1", &format!("{FIXTURES}{filename}")],
        );
        media::prepare_for_project(&mut cmd, Some(dir.path()), doc.project()).unwrap();
        doc.execute(cmd).unwrap();
    };
    set_sample(&mut doc, "tone-stereo.flac");
    let original = offline(&doc, &path, "48000");
    let (mut engine, mut input) =
        LiveEngine::new_with_audio(doc.project(), SAMPLE_RATE, Arc::default(), Some(&path));
    input.transport(TransportCommand::Play);
    let live = play(&mut engine, BEAT + LOOKAHEAD);
    assert!(live.iter().any(|frame| frame[0].abs() > 0.01));
    assert_same_audio(&live[LOOKAHEAD..], &original.frames[..BEAT]);

    // The lossless fixtures contain the same waveform; Vorbis changes the samples.
    set_sample(&mut doc, "tone-stereo.ogg");
    input.update(doc.project());
    let updated = offline(&doc, &path, "48000");
    assert!(
        original.frames[2 * BEAT..]
            .iter()
            .zip(&updated.frames[2 * BEAT..])
            .any(|(before, after)| (before[0] - after[0]).abs() > 0.001)
    );
    let live = play(&mut engine, 2 * BEAT);
    assert_same_audio(&live[BEAT..], &updated.frames[2 * BEAT..3 * BEAT]);

    doc.project().save(&path).unwrap();
    let session = Session::start_with_options(
        Some(path.clone()),
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    assert_eq!(
        session.execute(Command::Status.into()).result.unwrap()["missing_audio"],
        json!([])
    );
    fs::remove_file(dir.path().join("audio/tone-stereo.ogg")).unwrap();
    session
        .execute(command("track volume", &["t1", "-3"]).into())
        .result
        .unwrap();
    let status = session.execute(Command::Status.into()).result.unwrap();
    assert_eq!(status["missing_audio"], json!(["audio/tone-stereo.ogg"]));
    let out = dir.path().join("missing.wav");
    let error = query::execute(
        doc.project(),
        Some(&path),
        0,
        &command("render", &[out.to_str().unwrap()]),
    )
    .unwrap_err();
    let error = error.downcast_ref::<CommandError>().unwrap();
    assert_eq!(error.code(), "missing_audio");
    assert_eq!(
        error.message(),
        "missing audio: audio/tone-stereo.ogg (mypad.sampler1)."
    );
}

#[test]
fn save_as_bundles_pad_only_samples_and_keeps_the_render_identical() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("source");
    fs::create_dir(&source).unwrap();
    let path = source.join("song.ffp");
    let mut doc = Document::new(Project::new("kit playback"));
    for (name, args) in [
        ("patch new", &["mypad"][..]),
        ("block add", &["mypad", "sampler"]),
        ("cable add", &["mypad", "sampler1.out", "out.in"]),
        ("kit new", &["beats"]),
        ("kit pad set", &["beats", "36", "mypad", "--pitch", "C4"]),
        ("kit pad set", &["beats", "38", "mypad", "--pitch", "C4"]),
        ("track add", &["drums", "--patch", "beats"]),
        ("note add", &["t1", "36", "0", "1"]),
        ("note add", &["t1", "38", "1", "1"]),
    ] {
        doc.execute(command(name, args)).unwrap();
    }
    let mut sample = command(
        "sample set",
        &["mypad", "sampler1", &format!("{FIXTURES}tone-stereo.flac")],
    );
    media::prepare_for_project(&mut sample, Some(&source), doc.project()).unwrap();
    doc.execute(sample).unwrap();
    doc.project().save(&path).unwrap();
    let expected = offline(&doc, &path, "48000");
    assert!(expected.frames.iter().any(|frame| frame[0].abs() > 0.01));

    let open = |path| {
        Session::start_with_options(
            Some(path),
            AudioOptions {
                no_audio: true,
                ..AudioOptions::default()
            },
            true,
        )
        .unwrap()
    };
    let bundle = dir.path().join("bundle");
    fs::create_dir(&bundle).unwrap();
    let copied = bundle.join("song.ffp");
    let session = open(path);
    assert_eq!(session.status().missing_audio, Vec::<String>::new());
    let saved = session.execute(command("save", &[copied.to_str().unwrap()]).into());
    assert_eq!(saved.result.unwrap()["copied"], 1);
    drop(session);
    fs::remove_dir_all(source).unwrap();
    let reopened = open(copied.clone());
    assert_eq!(reopened.status().missing_audio, Vec::<String>::new());
    let saved = Document::new(reopened.snapshot().as_ref().clone());
    assert_same_audio(&offline(&saved, &copied, "48000").frames, &expected.frames);

    fs::remove_file(bundle.join("audio/tone-stereo.flac")).unwrap();
    let out = bundle.join("missing.wav");
    let error = query::execute(
        saved.project(),
        Some(&copied),
        0,
        &command("render", &[out.to_str().unwrap()]),
    )
    .unwrap_err();
    let error = error.downcast_ref::<CommandError>().unwrap();
    assert_eq!(error.code(), "missing_audio");
    assert_eq!(
        error.message(),
        "missing audio: audio/tone-stereo.flac (mypad.sampler1)."
    );
}

#[test]
fn resampling_preserves_rms_and_onset_time() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let doc = song(&path);
    let levels = |pcm: ff_dsp::Pcm| {
        let onset = pcm
            .frames
            .iter()
            .position(|frame| frame[0].abs() > 0.01)
            .expect("audible clip");
        let power = pcm
            .frames
            .iter()
            .map(|frame| f64::from(frame[0]).powi(2))
            .sum::<f64>();
        (
            10.0 * (power / pcm.frames.len() as f64).log10(),
            onset as f64 / f64::from(pcm.rate),
        )
    };
    let (db_44, start_44) = levels(offline(&doc, &path, "44100"));
    let (db_48, start_48) = levels(offline(&doc, &path, "48000"));
    assert!((db_44 - db_48).abs() < 0.2);
    assert!((start_44 - start_48).abs() < 0.001);
    assert!((start_48 - 2.0).abs() < 0.001);
}

#[test]
fn live_move_and_import_match_fresh_renders_from_the_playhead() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = song(&path);
    let (mut engine, mut input) =
        LiveEngine::new_with_audio(doc.project(), SAMPLE_RATE, Arc::default(), Some(&path));
    input.transport(TransportCommand::Play);
    let mut cursor = 4 * BEAT + BEAT / 4;
    drop(play(&mut engine, cursor));
    doc.execute(command("clip move", &["c1", "4.125"])).unwrap();
    for add_second in [false, true] {
        if add_second {
            import(&mut doc, dir.path(), "tone-stereo.ogg", "4.25");
        }
        input.update(doc.project());
        let expected = offline(&doc, &path, "48000");
        let actual = play(&mut engine, 1024 + LOOKAHEAD);
        assert_same_audio(
            &actual[LOOKAHEAD..],
            &expected.frames[cursor..cursor + 1024],
        );
        cursor += actual.len();
    }
}

#[test]
fn deleting_audio_is_reported_after_an_edit_without_stopping_the_session() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    let mut doc = song(&path);
    import(&mut doc, dir.path(), "tone-mono.wav", "4");
    doc.project().save(&path).unwrap();
    let session = Session::start_with_options(
        Some(path.clone()),
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let status = || {
        session
            .execute(Command::Status.into())
            .result
            .expect("status succeeds")
    };
    assert_eq!(status()["missing_audio"], json!([]));
    session.execute(command("play", &[]).into()).result.unwrap();
    fs::remove_file(dir.path().join("audio/tone-stereo.flac")).unwrap();
    fs::write(dir.path().join("audio/tone-mono.wav"), b"unreadable").unwrap();
    session
        .execute(command("clip move", &["c1", "6"]).into())
        .result
        .unwrap();
    let live = status();
    assert_eq!(live["transport"]["playing"], true);
    assert_eq!(
        live["missing_audio"],
        json!(["audio/tone-mono.wav", "audio/tone-stereo.flac"])
    );
    let out = dir.path().join("out.wav");
    let error = query::execute(
        &session.snapshot(),
        Some(&path),
        0,
        &command("render", &[out.to_str().unwrap()]),
    )
    .unwrap_err();
    let error = error.downcast_ref::<CommandError>().unwrap();
    assert_eq!(error.code(), "missing_audio");
    assert_eq!(
        error.message(),
        "missing audio: audio/tone-mono.wav (c2), audio/tone-stereo.flac (c1)."
    );
    assert!(!out.exists());

    // Loading the saved project still succeeds with the same two missing sources.
    let reopened = Session::start_with_options(
        Some(path),
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    assert_eq!(
        reopened.status().missing_audio,
        ["audio/tone-mono.wav", "audio/tone-stereo.flac"]
    );
}
