//! Rendering through the public patch commands and mixer.
use ff_core::{Command, Document, Project};
use ff_dsp::{Master, Mixer, SAMPLE_RATE, render};

fn song(commands: &[&str]) -> Document {
    let mut song = Document::new(Project::new("patch test"));
    edit(&mut song, "patch new mypad --from init");
    edit(&mut song, "track add test --patch mypad");
    for cmd in commands {
        edit(&mut song, cmd);
    }
    song
}

fn edit(song: &mut Document, cmd: &str) {
    let mut words = cmd.split_whitespace();
    let name = format!(
        "{} {}",
        words.next().expect("group"),
        words.next().expect("command")
    );
    song.execute(
        Command::parse_text(&name, &words.collect::<Vec<_>>()).expect("valid test command"),
    )
    .expect("valid fixture edit");
}

fn centroid(stereo: &[f32]) -> f64 {
    let n = stereo.len() / 2;
    let mono = stereo
        .as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .map(|(i, frame)| {
            let window = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
            window * f64::from(frame[0])
        })
        .collect::<Vec<_>>();
    let (weighted, energy) = (1..=n / 2).fold((0.0, 0.0), |(weighted, energy), k| {
        let step = std::f64::consts::TAU * k as f64 / n as f64;
        let (re, im) = mono
            .iter()
            .enumerate()
            .fold((0.0, 0.0), |(re, im), (i, sample)| {
                let (s, c) = (step * i as f64).sin_cos();
                (re + sample * c, im + sample * s)
            });
        let power = re * re + im * im;
        (weighted + k as f64 * power, energy + power)
    });
    weighted / energy * f64::from(SAMPLE_RATE) / n as f64
}

#[test]
fn cutoff_and_envelope_shapes_change_brightness() {
    let mut song = song(&["note add t1 C3 0 2", "block set mypad filter1.cutoff 500"]);
    let dark = render(song.project(), None);
    edit(&mut song, "block set mypad filter1.cutoff 5000");
    let bright = render(song.project(), None);
    let window = 14_400 * 2..16_800 * 2;
    assert!(centroid(&dark[window.clone()]) < centroid(&bright[window.clone()]) * 0.8);

    for command in [
        "block set mypad filter1.cutoff 500",
        "block add mypad env",
        "block set mypad env2.attack 0.001",
        "block set mypad env2.decay 0.07",
        "block set mypad env2.sustain 0",
        "block set mypad env2.velocity 0",
        "cable add mypad env2.out filter1.cutoff --amount 48",
    ] {
        edit(&mut song, command);
    }
    let swept = render(song.project(), None);
    assert!(centroid(&swept[..4_800]) > centroid(&swept[window]) * 1.25);
}

fn pitch(stereo: &[f32]) -> f64 {
    let crossings = stereo
        .as_chunks::<2>()
        .0
        .iter()
        .map(|f| f64::from(f[0]))
        .collect::<Vec<_>>();
    let crossings = crossings
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] <= 0.0 && pair[1] > 0.0)
        .map(|(i, pair)| i as f64 - pair[0] / (pair[1] - pair[0]))
        .collect::<Vec<_>>();
    f64::from(SAMPLE_RATE) * (crossings.len() - 1) as f64
        / (crossings[crossings.len() - 1] - crossings[0])
}

#[test]
fn a_voice_lfo_modulates_pitch_per_note() {
    let mut song = song(&[
        "note add t1 A4 0 2",
        "block set mypad osc1.wave sine",
        "block add mypad lfo",
    ]);
    let plain = render(song.project(), None);
    edit(
        &mut song,
        "cable add mypad lfo1.out osc1.pitch --amount 0.5",
    );
    let vibrato = render(song.project(), None);
    let difference = |audio: &[f32]| {
        (pitch(&audio[1920 * 2..2880 * 2]) - pitch(&audio[6720 * 2..7680 * 2])).abs()
    };
    assert!(difference(&plain) < 0.03);
    assert!(difference(&vibrato) > 15.0);
    let mut mixer = Mixer::new(song.project());
    let latency = Master::new(song.project().master(), SAMPLE_RATE).latency();
    let mut chunks = vec![0.0; vibrato.len() + latency * 2];
    for chunk in chunks.chunks_mut(126) {
        mixer.process(chunk);
    }
    assert_eq!(chunks[latency * 2..], vibrato);
    edit(&mut song, "note add t1 A4 3 2");
    let repeats = render(song.project(), None);
    assert_eq!(&repeats[..9_600], &repeats[144_000..153_600]);
}

#[test]
fn noise_repeats_and_unrouted_patches_are_silent() {
    let mut song = song(&[
        "patch new static",
        "track patch t1 static",
        "block add static noise",
        "note add t1 C3 0 1",
    ]);
    assert!(
        render(song.project(), None)
            .iter()
            .all(|sample| sample.to_bits() == 0)
    );
    edit(&mut song, "cable add static noise1.out out.in");
    let a = render(song.project(), None);
    let b = render(song.project(), None);
    assert_eq!(a.len(), (24_240 + 4_800) * 2);
    assert!(a[..48_000].iter().any(|sample| sample.abs() > 0.01));
    assert!(a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits()));
    assert!(a[24_240 * 2..].iter().all(|x| x.abs() < f32::EPSILON));
}

#[test]
fn voice_output_sums_inputs_and_waits_for_the_longest_envelope() {
    let song = song(&[
        "patch new direct",
        "track patch t1 direct",
        "note add t1 C3 0 1 --vel 127",
        "block add direct amp",
        "cable add direct note.vel amp1.in",
        "cable add direct note.vel out.in",
        "cable add direct amp1.out out.in",
        "block add direct env",
        "block add direct env",
        "block set direct env2.release 0.4",
    ]);
    let audio = render(song.project(), None);
    assert_eq!(audio.len(), (43_200 + 4_800) * 2);
    assert!((audio[0] - 0.502_377_3).abs() < 1e-6);
}

#[test]
fn init_chord_stays_below_full_scale() {
    let song = song(&[
        "track patch t1 init",
        "note add t1 C4 0 1 --vel 127",
        "note add t1 E4 0 1 --vel 127",
        "note add t1 G4 0 1 --vel 127",
        "note add t1 B4 0 1 --vel 127",
        "note add t1 D5 0 1 --vel 127",
        "note add t1 F5 0 1 --vel 127",
    ]);
    let peak = render(song.project(), None)
        .into_iter()
        .map(f32::abs)
        .fold(0.0, f32::max);
    assert!(peak > 0.1 && peak < 1.0, "peak {peak}");
}
