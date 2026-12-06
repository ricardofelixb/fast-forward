//! Note edges from synthetic mono capture, without a device.
#![forbid(unsafe_code)]

use std::f64::consts::TAU;

use ff_dsp::{HumNoteEdge, HumNoteStream, HumSpan, PitchDetector};

const RATES: [u32; 4] = [32_000, 44_100, 48_000, 96_000];

fn hz(midi: f64) -> f64 {
    440.0 * 2.0_f64.powf((midi - 69.0) / 12.0)
}

fn tone(rate: u32, frames: usize, midi: f64, dbfs: f64) -> Vec<f32> {
    harmonic_tone(rate, frames, midi, dbfs, 0.0, 0.0)
}

#[expect(clippy::cast_possible_truncation, reason = "capture samples are f32")]
fn harmonic_tone(
    rate: u32,
    frames: usize,
    midi: f64,
    dbfs: f64,
    second: f64,
    third: f64,
) -> Vec<f32> {
    let gain = (2.0 / (1.0 + second * second + third * third)).sqrt() * 10.0_f64.powf(dbfs / 20.0);
    let step = TAU * hz(midi) / f64::from(rate);
    (0..frames)
        .map(|frame| {
            let phase = step * frame as f64 + 0.37;
            (gain * (phase.sin() + second * (2.0 * phase).sin() + third * (3.0 * phase).sin()))
                as f32
        })
        .collect()
}

fn span(samples: &[f32], rate: u32, generation: u64, first_frame: u64) -> HumSpan<'_> {
    HumSpan {
        generation,
        first_frame,
        rate,
        discontinuity: false,
        samples,
    }
}

#[test]
fn hum_note_stream_attacks_high_notes_within_40_ms() {
    for rate in RATES {
        for lead_ms in [0, 203, 207] {
            let lead = rate as usize * lead_ms / 1_000;
            let mut pcm = vec![0.0; lead];
            pcm.extend(tone(rate, rate as usize / 5, 72.0, -20.0));
            let edges = replay(&pcm, rate, &[127]);
            assert_eq!(pitches(&edges), [(72, 100)], "{rate} Hz: {edges:?}");
            let delay_ms = (edges[0].frame - lead as u64) * 1_000 / u64::from(rate);
            assert!(delay_ms <= 40, "{rate} Hz at {lead_ms} ms: {delay_ms} ms");
        }
    }
}

#[test]
#[expect(clippy::cast_possible_truncation, reason = "capture samples are f32")]
fn hum_note_stream_holds_the_highest_note_through_vibrato() {
    for rate in RATES {
        let mut phase: f64 = 0.37;
        let pcm: Vec<_> = (0..rate * 4 / 5)
            .map(|frame| {
                let seconds = f64::from(frame) / f64::from(rate);
                let midi = 84.0 + 0.3 * (TAU * 5.5 * seconds).sin();
                let sample = (0.5 * phase.sin()) as f32;
                phase += TAU * hz(midi) / f64::from(rate);
                sample
            })
            .collect();
        let edges = replay(&pcm, rate, &[127]);
        assert_eq!(pitches(&edges), [(84, 100)], "{rate} Hz: {edges:?}");
    }
}

#[test]
fn hum_note_stream_uses_the_fundamental_when_the_second_harmonic_dominates() {
    for rate in [48_000, 32_000, 44_100, 96_000] {
        let frames = rate as usize / 5;
        for midi in [45, 36, 40, 48, 52, 55, 57, 59, 60, 72] {
            let mut pcm = vec![0.0; frames];
            pcm.extend(harmonic_tone(
                rate,
                3 * frames,
                f64::from(midi),
                -25.0,
                3.0,
                0.0,
            ));
            let edges = replay(&pcm, rate, &[127]);
            assert_eq!(pitches(&edges), [(midi, 100)], "{rate} Hz: {edges:?}");
            assert_delay(edges[0].frame, frames as u64, rate);
        }
    }
}

fn first_analysis(detector: &PitchDetector) -> usize {
    // The ~24 ms short window is four hops shorter than the ~64 ms window.
    detector.window_frames() - 4 * detector.hop_frames()
}

#[test]
fn hum_note_edges_attack_on_second_voiced_hop() {
    let rate = 48_000;
    let detector = PitchDetector::new(rate).unwrap();
    let decision = first_analysis(&detector) + detector.hop_frames();
    let pcm = tone(rate, decision + 4 * detector.hop_frames(), 57.49, -41.0);
    let mut stream = HumNoteStream::default();
    let mut edges = Vec::new();
    let start = 123;
    stream.push(span(&pcm[..decision - 1], rate, 7, start), |edge| {
        edges.push(edge);
    });
    assert_eq!(edges, []);
    stream.push(
        span(&pcm[decision - 1..], rate, 7, start + decision as u64 - 1),
        |edge| edges.push(edge),
    );
    assert_eq!(
        edges,
        [HumNoteEdge {
            generation: 7,
            frame: start + decision as u64,
            pitch: 57,
            velocity: 100,
        }]
    );
}

#[expect(clippy::cast_possible_truncation, reason = "capture samples are f32")]
fn noise(frames: usize, dbfs: f64) -> impl Iterator<Item = f32> {
    let gain = (3.0_f64.sqrt() * 10.0_f64.powf(dbfs / 20.0)) as f32;
    let mut seed = 41_u32;
    (0..frames).map(move |_| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        gain * ((seed >> 16) as f32 / 32_768.0 - 1.0)
    })
}

#[test]
fn hum_note_stream_starts_a_quiet_or_breathy_hum_over_a_low_floor() {
    for rate in RATES {
        let frames = rate as usize / 4;
        for breath_dbfs in [-70.0, -52.0] {
            let mut pcm: Vec<_> = noise(frames, -70.0).collect();
            pcm.extend(
                tone(rate, frames, 57.0, -45.0)
                    .into_iter()
                    .zip(noise(frames, breath_dbfs))
                    .map(|(voice, breath)| voice + breath),
            );
            let edges = replay(&pcm, rate, &[127]);
            assert_eq!(
                pitches(&edges),
                [(57, 100)],
                "{rate} Hz with breath at {breath_dbfs} dBFS: {edges:?}"
            );
            assert_delay(edges[0].frame, frames as u64, rate);
        }
    }
}

#[test]
fn hum_note_stream_attacks_after_a_breath() {
    let rate = 48_000;
    let frames = |ms| rate as usize * ms / 1_000;
    for (breath_dbfs, breath_ms, hum_dbfs) in [
        (-40.0, 300, -35.0),
        (-40.0, 150, -38.0),
        (-45.0, 300, -40.0),
        (-30.0, 300, -26.0),
        (-50.0, 300, -45.0),
        // Even a settled floor has to recover when the input gets much quieter.
        (-25.0, 4_000, -45.0),
    ] {
        let mut pcm: Vec<_> = noise(frames(500), -70.0).collect();
        pcm.extend(noise(frames(breath_ms), breath_dbfs));
        let onset = pcm.len() as u64;
        pcm.extend(
            harmonic_tone(rate, frames(600), 57.0, hum_dbfs, 0.5, 0.25)
                .into_iter()
                .zip(noise(frames(600), -70.0))
                .map(|(hum, floor)| hum + floor),
        );
        let edges = replay(&pcm, rate, &[127]);
        assert_eq!(
            pitches(&edges),
            [(57, 100)],
            "{breath_dbfs} dBFS breath for {breath_ms} ms then {hum_dbfs} dBFS hum: {edges:?}"
        );
        assert_delay(edges[0].frame, onset, rate);
    }
}

#[test]
fn hum_note_stream_rejects_room_noise_even_with_a_periodic_component() {
    let rate = 48_000;
    let frames = rate as usize / 3;
    let mut pcm: Vec<_> = noise(2 * rate as usize, -38.0).collect();
    // A fan can settle into a steady pitch without getting louder.
    pcm.extend(
        tone(rate, frames, 57.0, -39.0)
            .into_iter()
            .zip(noise(frames, -55.0))
            .map(|(fan, background)| fan + background),
    );
    let edges = replay(&pcm, rate, &[127]);
    assert_eq!(edges, []);
}

#[test]
fn hum_note_edges_pcm_hysteresis_and_unvoiced_input() {
    let rate = 48_000;
    let frames = rate as usize / 5;
    let mut pcm = tone(rate, frames, 57.0, -62.0);
    pcm.extend(vec![0.0; frames]);
    let attack = pcm.len() as u64;
    pcm.extend(tone(rate, frames, 57.0, -41.8));
    // These round to A#3 but still fall within the A3 hold band.
    let held = tone(rate, 3 * frames, 57.60, -41.8);
    pcm.extend_from_slice(&held[..frames]);
    pcm.extend(held[frames..2 * frames].iter().map(|sample| sample * 0.174));
    let release = pcm.len() as u64;
    pcm.extend(held[2 * frames..].iter().map(|sample| sample * 0.039));
    let edges = replay(&pcm, rate, &[127]);
    assert_eq!(pitches(&edges), [(57, 100), (57, 0)], "{edges:?}");
    assert_delay(edges[0].frame, attack, rate);
    assert_release_delay(edges[1].frame, release, rate);
}

#[test]
fn hum_note_stream_bridges_short_dips_but_releases_on_a_stop() {
    for rate in RATES {
        let frames = |ms| rate as usize * ms / 1_000;
        for midi in [36, 57, 72] {
            for dip_ms in [60, 80, 120] {
                let mut pcm = tone(rate, frames(203), f64::from(midi), -20.0);
                pcm.resize(pcm.len() + frames(dip_ms), 0.0);
                pcm.extend(tone(rate, frames(211), f64::from(midi), -20.0));
                let stop = pcm.len() as u64;
                pcm.resize(pcm.len() + frames(200), 0.0);
                let edges = replay(&pcm, rate, &[127]);
                assert_eq!(
                    pitches(&edges),
                    [(midi, 100), (midi, 0)],
                    "{rate} Hz, MIDI {midi}, {dip_ms} ms dip: {edges:?}"
                );
                assert_release_delay(edges[1].frame, stop, rate);
            }
        }
    }
}

#[test]
#[expect(clippy::cast_possible_truncation, reason = "capture samples are f32")]
fn singing_holds_a_vowel_during_a_brief_dip_but_follows_a_semitone_step() {
    let rate = 48_000;
    let mut phase: f64 = 0.37;
    // Model the continuous, well-voiced dip in Vocadito 10 near 4.23 s.
    // The rounded pitch falls for several hops without a new vocal attack.
    let pcm: Vec<_> = (0..rate * 4 / 5)
        .map(|frame| {
            let ms = f64::from(frame) * 1_000.0 / f64::from(rate);
            let midi = if (235.0..355.0).contains(&ms) {
                47.0 - 0.92 * (TAU * (ms - 235.0) / 240.0).sin().powi(2)
            } else if ms >= 500.0 {
                46.0
            } else {
                47.0
            };
            let sample = (0.16 * (phase.sin() + 0.4 * (2.0 * phase).sin())) as f32;
            phase += TAU * hz(midi) / f64::from(rate);
            sample
        })
        .collect();
    let edges = replay(&pcm, rate, &[64]);
    assert_eq!(
        pitches(&edges),
        [(47, 100), (47, 0), (46, 100)],
        "{edges:?}"
    );
    assert_delay(edges[2].frame, u64::from(rate) / 2, rate);
}

#[test]
fn a_low_sung_note_does_not_wait_for_old_samples_to_leave_the_window() {
    let rate = 48_000;
    let frames = |ms| rate as usize * ms / 1_000;
    let mut pcm = harmonic_tone(rate, frames(200), 51.4, -14.0, 0.5, 0.25);
    let step = pcm.len() as u64;
    pcm.extend(harmonic_tone(rate, frames(180), 48.3, -18.0, 0.5, 0.25));
    let edges = replay(&pcm, rate, &[64]);
    assert_eq!(
        pitches(&edges),
        [(51, 100), (51, 0), (48, 100)],
        "{edges:?}"
    );
    assert!(
        (step..=step + frames(45) as u64).contains(&edges[2].frame),
        "{edges:?}"
    );
}

#[test]
#[expect(clippy::cast_possible_truncation, reason = "capture samples are f32")]
fn a_harmonic_bass_vowel_does_not_flip_octaves() {
    let rate = 48_000;
    let hz = 440.0 * 2.0_f64.powf((40.0 - 69.0) / 12.0);
    let pcm: Vec<_> = (0..16_000)
        .map(|i| {
            let phase = TAU * hz * f64::from(i) / f64::from(rate);
            (0.3 / 3.5 * phase.sin() + 0.3 * (2.0 * phase).sin()) as f32
        })
        .collect();
    let edges = replay(&pcm, rate, &[64]);
    assert_eq!(pitches(&edges), [(40, 100)], "{edges:?}");
}

#[test]
#[expect(clippy::cast_possible_truncation, reason = "capture samples are f32")]
fn click_bleed_does_not_retrigger_a_quiet_vowel() {
    let rate = 48_000;
    // A 250 Hz vowel shares harmonics with both beats of the click.
    for (vowel_hz, midi) in [(185.0, 54), (250.0, 59)] {
        let mut pcm: Vec<_> = (0..120_000)
            .map(|i| {
                let phase = TAU * vowel_hz * f64::from(i - 4_800) / f64::from(rate);
                if i < 4_800 {
                    0.0
                } else {
                    (0.025 * (phase.sin() + 0.4 * (2.0 * phase).sin())) as f32
                }
            })
            .collect();
        let gain = 10.0_f64.powf(-24.0 / 20.0);
        for (beat, start) in (0..pcm.len()).step_by(24_000).enumerate() {
            let hz = if beat % 4 == 0 { 1_500.0 } else { 1_000.0 };
            let step = TAU * hz / f64::from(rate);
            for (i, sample) in pcm[start..start + 960].iter_mut().enumerate() {
                *sample += (gain * (step * i as f64).sin()) as f32;
            }
        }
        let edges = replay(&pcm, rate, &[64]);
        assert_eq!(pitches(&edges), [(midi, 100)], "{vowel_hz} Hz: {edges:?}");
    }
}

#[test]
fn a_quick_sung_rearticulation_restarts_the_same_key() {
    let rate = 48_000;
    let frames = |ms| rate as usize * ms / 1_000;
    let mut pcm = harmonic_tone(rate, frames(460), 54.1, -15.0, 0.45, 0.3);
    for (onset, amplitude) in [(200, 2.7_f32), (320, 2.8_f32)] {
        let dip = &mut pcm[frames(onset - 40)..frames(onset)];
        let len = dip.len() as f32;
        for (i, x) in dip.iter_mut().enumerate() {
            *x *= 1.0 - 0.65 * i as f32 / len;
        }
        for x in &mut pcm[frames(onset)..frames(onset + 28)] {
            *x *= amplitude;
        }
    }
    let edges = replay(&pcm, rate, &[64]);
    assert_eq!(
        pitches(&edges),
        [(54, 100), (54, 0), (54, 100), (54, 0), (54, 100)],
        "{edges:?}"
    );
    for (off, on, onset) in [(1, 2, 200), (3, 4, 320)] {
        assert_eq!(edges[off].frame, edges[on].frame);
        assert!(
            (frames(onset) as u64..=frames(onset + 65) as u64).contains(&edges[on].frame),
            "{edges:?}"
        );
    }
}

fn assert_release_delay(frame: u64, stop: u64, rate: u32) {
    let allowed = stop..=stop + u64::from(rate) * 180 / 1_000;
    assert!(
        allowed.contains(&frame),
        "{rate} Hz: {frame} outside {allowed:?}"
    );
}

#[expect(clippy::cast_possible_truncation, reason = "capture samples are f32")]
fn phrase(rate: u32, vibrato_ms: usize) -> (Vec<f32>, [u64; 5]) {
    let r = rate as usize;
    // 1 s of A3, then vibrato and a legato step to B3.
    let step = r + r * vibrato_ms / 1_000;
    let gap = step + r / 2;
    let restart = gap + r / 5;
    let end = restart + 2 * r / 5;
    let mut phase: f64 = 0.37;
    let pcm = (0..end + r / 5)
        .map(|frame| {
            if (gap..restart).contains(&frame) || frame >= end {
                return 0.0;
            }
            let midi = if frame < r {
                57.0
            } else if frame < step {
                let seconds = (frame - r) as f64 / f64::from(rate);
                57.0 + 0.35 * (TAU * 5.0 * seconds).sin()
            } else {
                59.0
            };
            let sample = (0.5 * phase.sin()) as f32;
            phase += TAU * hz(midi) / f64::from(rate);
            sample
        })
        .collect();
    (
        pcm,
        [0, step as u64, gap as u64, restart as u64, end as u64],
    )
}

fn replay(pcm: &[f32], rate: u32, sizes: &[usize]) -> Vec<HumNoteEdge> {
    let mut stream = HumNoteStream::default();
    let mut edges = Vec::new();
    let mut start = 0;
    for &size in sizes.iter().cycle() {
        let end = (start + size).min(pcm.len());
        stream.push(span(&pcm[start..end], rate, 7, start as u64), |edge| {
            edges.push(edge);
        });
        if end == pcm.len() {
            break;
        }
        start = end;
    }
    edges
}

fn pitches(edges: &[HumNoteEdge]) -> Vec<(u8, u8)> {
    edges
        .iter()
        .map(|edge| (edge.pitch, edge.velocity))
        .collect()
}

fn assert_delay(frame: u64, source: u64, rate: u32) {
    let allowed = source..=source + u64::from(rate / 10);
    assert!(
        allowed.contains(&frame),
        "{rate} Hz: {frame} outside {allowed:?}"
    );
}

#[test]
fn hum_note_stream_phrase_edges_and_timing() {
    for rate in RATES {
        // Eight phases of the 200 ms vibrato, at two offsets within the analysis hop.
        for vibrato_ms in (400..600).step_by(25) {
            let (pcm, [attack, step, gap, restart, end]) = phrase(rate, vibrato_ms);
            let edges = replay(&pcm, rate, &[pcm.len()]);
            assert_eq!(
                pitches(&edges),
                [(57, 100), (57, 0), (59, 100), (59, 0), (59, 100), (59, 0)],
                "{rate} Hz, {vibrato_ms} ms of vibrato: {edges:?}"
            );
            let detector = PitchDetector::new(rate).unwrap();
            let window = first_analysis(&detector) as u64;
            let hop = detector.hop_frames() as u64;
            assert_eq!(edges[0].frame, window + hop);
            assert_eq!(edges[1].frame, edges[2].frame);
            for (index, (edge, source)) in edges
                .iter()
                .zip([attack, step, step, gap, restart, end])
                .enumerate()
            {
                assert_eq!(edge.generation, 7);
                if matches!(index, 3 | 5) {
                    assert_release_delay(edge.frame, source, rate);
                } else {
                    assert_delay(edge.frame, source, rate);
                }
                assert_eq!((edge.frame - window) % hop, 0);
            }
            if vibrato_ms == 400 {
                for sizes in [&[1][..], &[127], &[1024], &[2, 313, 2049, 1, 17, 801]] {
                    assert_eq!(replay(&pcm, rate, sizes), edges, "{rate} Hz: {sizes:?}");
                }
            }
        }
    }
}

#[test]
fn hum_note_stream_breaks_release_once_and_require_fresh_evidence() {
    let old_rate = 48_000;
    let old_start = 175;
    let old_detector = PitchDetector::new(old_rate).unwrap();
    let old_decision = old_detector.window_frames() + old_detector.hop_frames();
    let old_pcm = tone(old_rate, old_decision + 17, 57.0, -20.0);
    let old_end = old_start + old_pcm.len() as u64;
    for (rate, generation, start, discontinuity) in [
        (old_rate, 7, old_end + 11, false),
        (old_rate, 8, old_end, false),
        (old_rate, 8, 0, false),
        (44_100, 7, old_end, false),
        (old_rate, 7, old_end, true),
    ] {
        let mut stream = HumNoteStream::default();
        let mut edges = Vec::new();
        stream.push(span(&old_pcm, old_rate, 7, old_start), |edge| {
            edges.push(edge);
        });
        assert_eq!(pitches(&edges), [(57, 100)]);
        edges.clear();

        let detector = PitchDetector::new(rate).unwrap();
        let decision = first_analysis(&detector) + detector.hop_frames();
        let pcm = tone(rate, decision, 59.0, -20.0);
        stream.push(
            HumSpan {
                discontinuity,
                ..span(&pcm[..decision - 1], rate, generation, start)
            },
            |edge| edges.push(edge),
        );
        assert_eq!(
            edges,
            [HumNoteEdge {
                generation: 7,
                frame: old_end,
                pitch: 57,
                velocity: 0
            }]
        );

        let last_frame = start + decision as u64 - 1;
        stream.push(
            span(&pcm[decision - 1..], rate, generation, last_frame),
            |edge| edges.push(edge),
        );
        assert_eq!(edges.len(), 2);
        assert_eq!(
            edges[1],
            HumNoteEdge {
                generation,
                frame: last_frame + 1,
                pitch: 59,
                velocity: 100
            }
        );
    }
}

#[test]
fn hum_note_stream_explicit_reset_clears_pending_attack_and_held_note() {
    let rate = 32_000;
    let detector = PitchDetector::new(rate).unwrap();
    let window = first_analysis(&detector);
    let decision = window + detector.hop_frames();
    let pcm = tone(rate, decision, 57.0, -20.0);
    let mut stream = HumNoteStream::default();
    let mut edges = Vec::new();

    stream.push(span(&pcm[..window], rate, 7, 0), |edge| edges.push(edge));
    assert_eq!(edges, []);
    assert_eq!(stream.reset(), None);
    // Keep the same frame sequence. Only the explicit reset distinguishes these spans.
    stream.push(span(&pcm[..decision - 1], rate, 7, window as u64), |edge| {
        edges.push(edge);
    });
    assert_eq!(edges, []);
    let last = (window + decision - 1) as u64;
    stream.push(span(&pcm[decision - 1..], rate, 7, last), |edge| {
        edges.push(edge);
    });
    let attack = HumNoteEdge {
        generation: 7,
        frame: last + 1,
        pitch: 57,
        velocity: 100,
    };
    assert_eq!(edges, [attack]);
    assert_eq!(
        stream.reset(),
        Some(HumNoteEdge {
            velocity: 0,
            ..attack
        })
    );
    assert_eq!(stream.reset(), None);
}
