use ff_core::{Document, Note, Project, Ticks};
use ff_dsp::{HumNoteStream, HumSpan};
use ff_engine::live::{EngineInput, LiveEngine, TransportCommand};

use super::{Singer, direct, edit, engine, level, render, tone};

const NO_NOTES: [&Note; 0] = [];

#[test]
fn hum_take_monitors_each_preset_exactly_like_keyboard_while_stopped() {
    let mut doc = Document::new(Project::new("presets"));
    edit(&mut doc, "track add", &["bass", "--patch", "sub-bass"]);
    edit(&mut doc, "track add", &["lead", "--patch", "lead"]);
    let phrase = [tone(69), vec![0.0; 32_768], tone(72), vec![0.0; 32_768]].concat();
    let history = doc.history_depths();
    let revision = doc.revision();
    let (mut output, mut input) = engine::new(doc.project(), 48_000);
    let (mut reference, mut keyboard) = engine::new(doc.project(), 48_000);
    let mut midi = keyboard.midi_router();
    let mut singer = Singer::enable(&mut input);
    let mut preset_samples = Vec::new();
    for track in ["t1", "t2"] {
        assert!(input.arm(track));
        assert!(keyboard.arm(track));
        let _ = level(&mut output);
        let _ = level(&mut reference);
        let mut detector = HumNoteStream::default();
        let mut onset_count = 0;
        let mut audible = Vec::new();
        for (index, samples) in phrase.chunks(733).enumerate() {
            let span = HumSpan {
                generation: 1,
                first_frame: singer.frame,
                rate: 44_100,
                discontinuity: false,
                samples,
            };
            singer.sing(samples);
            detector.push(span, |edge| {
                onset_count += usize::from(edge.velocity > 0);
                midi.handle(&[0x90, edge.pitch, edge.velocity]);
            });
            if index % 3 != 1 {
                // Output has a different rate, frame count and service cadence than capture.
                let frames = [257, 601, 479, 1231, 509][index % 5];
                let actual = render(&mut output, frames);
                let expected = render(&mut reference, frames);
                assert!(
                    actual
                        .iter()
                        .zip(expected)
                        .all(|(a, b)| a.to_bits() == b.to_bits())
                );
                audible.push(actual.iter().any(|sample| sample.abs() > 0.0001));
                if index < 12 {
                    preset_samples.extend(actual.into_iter().map(f32::to_bits));
                }
            }
        }
        assert_eq!(onset_count, 2);
        assert_eq!(
            audible
                .windows(2)
                .filter(|pair| !pair[0] && pair[1])
                .count(),
            2,
            "{track}: {audible:?}"
        );
        assert!(!input.status().playing);
        assert!(!input.commit_recording(&mut doc).unwrap());
    }
    let (bass, lead) = preset_samples.split_at(preset_samples.len() / 2);
    assert_ne!(bass, lead);
    assert_eq!(doc.revision(), revision);
    assert_eq!(doc.history_depths(), history);
}

#[test]
fn hum_take_uses_fresh_evidence_and_the_consuming_tempo_then_saves_and_undoes() {
    let mut doc = direct();
    let (mut output, mut input) = engine::new(doc.project(), 48_000);
    let mut singer = Singer::enable(&mut input);
    let _ = level(&mut output);
    let tone = tone(69);
    let silence = [0.0; 4096];
    singer.sing(&tone);
    assert!(level(&mut output).abs() > 0.1);
    let old = singer.clock.stamp().unwrap();
    singer.sing(&silence);
    singer.sing(&tone);
    assert!(input.record());
    assert!(input.enable_hum().is_none());
    let history = doc.history_depths().0;
    assert!(level(&mut output).abs() < f32::EPSILON);
    singer.push(old, &tone);
    assert!(
        render(&mut output, 24_000 - 2048)
            .iter()
            .all(|s| s.abs() < f32::EPSILON)
    );
    assert_eq!(input.status().position.to_bits(), 1.0_f64.to_bits());
    singer.sing(&tone); // Decide at 120 BPM but do not step the output yet.
    edit(&mut doc, "tempo set", &["180"]);
    input.update(doc.project());
    assert!(render(&mut output, 480).last().unwrap().abs() > 0.1);
    singer.sing(&silence);
    drop(render(&mut output, 480));
    singer.sing(&tone);
    singer.sing(&silence);
    drop(render(&mut output, 480));
    assert!(input.record());
    let _ = level(&mut output);
    assert!(input.commit_recording(&mut doc).unwrap());
    assert_eq!(doc.history_depths().0, history + 2); // Tempo plus one take.
    let notes = doc.project().tracks()[0].notes();
    assert_eq!(notes.len(), 2);
    assert_eq!((notes[0].pitch().midi(), notes[0].vel()), (69, 100));
    assert_eq!(notes[0].start(), "0.97".parse().unwrap());
    assert_eq!(notes[0].length(), "0.03".parse().unwrap());
    assert_eq!(notes[1].length(), Ticks::ONE);
    assert_eq!(doc.project().tracks()[1].notes(), NO_NOTES);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("take.ffp");
    doc.project().save(&file).unwrap();
    let reopened = Project::load(&file).unwrap();
    assert_eq!(reopened.tracks()[0].notes(), notes);
    doc.undo().unwrap();
    assert_eq!(doc.project().tracks()[0].notes(), NO_NOTES);
}

#[test]
fn hum_take_finishes_on_the_old_arm_and_can_disable_during_a_take() {
    let mut doc = direct();
    let (mut output, mut input) = engine::new(doc.project(), 48_000);
    assert!(input.record());
    assert!(input.enable_hum().is_none());
    assert!(input.record());
    let _ = level(&mut output);
    assert!(!input.commit_recording(&mut doc).unwrap());

    let mut singer = Singer::enable(&mut input);
    assert!(input.record());
    let _ = level(&mut output);
    let note = tone(69);
    singer.sing(&note);
    assert!(level(&mut output).abs() > 0.1);
    singer.sing(&[0.0; 4096]);
    singer.sing(&note);
    assert!(input.arm("t2"));
    assert!(!input.recording());
    assert!(level(&mut output).abs() < f32::EPSILON);
    assert!(input.commit_recording(&mut doc).unwrap());
    assert_eq!(doc.project().tracks()[0].notes().len(), 1);
    assert_eq!(doc.project().tracks()[1].notes(), NO_NOTES);

    assert!(input.record());
    let _ = level(&mut output);
    singer.sing(&note);
    assert!(level(&mut output).abs() > 0.1);
    singer.sing(&[0.0; 4096]);
    singer.sing(&note);
    let disable_at = Ticks::try_from(input.status().position).unwrap();
    input.disable_hum();
    assert!(level(&mut output).abs() < f32::EPSILON);
    assert!(input.recording());
    assert!(input.enable_hum().is_none());
    assert!(input.record());
    let _ = level(&mut output);
    assert!(input.commit_recording(&mut doc).unwrap());
    let notes = doc.project().tracks()[1].notes();
    assert_eq!(notes.len(), 1);
    assert_eq!(
        Ticks::try_from(notes[0].start().beats() + notes[0].length().beats()).unwrap(),
        disable_at
    );
}

#[test]
fn hum_take_loop_preview_is_adopted_once_and_outlives_the_live_source() {
    fn after_wrap() -> (LiveEngine, EngineInput, Document, Singer, super::HumStamp) {
        let mut doc = direct();
        edit(&mut doc, "loop set", &["1", "1.25"]);
        edit(&mut doc, "loop on", &[]);
        // Make a same-pitch scheduled note audible late in the pass, independent of capture.
        edit(
            &mut doc,
            "note add",
            &["t1", "A4", "1.17", "0.05", "--vel", "64"],
        );
        let (mut output, mut input) = engine::new(doc.project(), 48_000);
        let mut singer = Singer::enable(&mut input);
        input.transport(TransportCommand::Seek("1".parse().unwrap()));
        assert!(input.record());
        output.process(&mut []);
        let note = tone(69);
        let old = singer.clock.stamp().unwrap();
        singer.sing(&note);
        assert!(level(&mut output).abs() > 0.1);
        singer.sing(&[0.0; 4096]);
        drop(render(&mut output, 128));
        drop(render(&mut output, 6000 - 2048 - 256));
        let across = render(&mut output, 256);
        assert!(across[..256].iter().all(|s| s.abs() < f32::EPSILON));
        assert!(across[256..].iter().any(|s| s.abs() > 0.1));
        assert_eq!(doc.project().tracks()[0].notes().len(), 1);
        (output, input, doc, singer, old)
    }

    let (mut actual, mut input, mut doc, mut singer, old) = after_wrap();
    let (mut preview, _preview_input, _, _preview_singer, _) = after_wrap();
    singer.push(old, &tone(69)); // This evidence was buffered before the wrap.
    assert!(
        render(&mut actual, 128)
            .iter()
            .zip(render(&mut preview, 128))
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
    drop(singer); // Loss must not release the sounding loop preview.
    assert!(input.commit_recording(&mut doc).unwrap());
    let notes = doc.project().tracks()[0].notes();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0].start(), "1".parse().unwrap());
    assert_eq!(notes[0].pitch().midi(), 69);
    // One remaining preview onset and one scheduled onset per loop, after adoption.
    let mut audible = true; // We are already inside the downbeat preview.
    let mut onsets = 0;
    for block in 0..130 {
        let rendered = render(&mut actual, 128);
        let reference = render(&mut preview, 128);
        assert!(
            rendered
                .iter()
                .zip(reference)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        let now = rendered.iter().any(|sample| sample.abs() > 0.1);
        if block == 0 {
            assert!(now, "source loss must leave the downbeat preview sounding");
        }
        onsets += usize::from(!audible && now);
        audible = now;
    }
    assert_eq!(onsets, 5);
    assert!(!input.commit_recording(&mut doc).unwrap());
}
