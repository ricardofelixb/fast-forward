use super::{Notes, PitchEstimate};

fn hop(notes: &mut Notes, midi: f64, rms_dbfs: f64, clarity: f64) {
    notes.observe(
        Some((
            rms_dbfs,
            Some(PitchEstimate {
                hz: 440.0 * 2.0_f64.powf((midi - 69.0) / 12.0),
                clarity,
                rms_dbfs,
            }),
        )),
        Some(rms_dbfs),
        |_| false,
    );
}

#[test]
fn hum_note_edges_level_clarity_and_consecutive_runs() {
    let mut notes = Notes::default();
    for (dbfs, clarity) in [(-49.0, 0.75), (-49.0, 0.749)] {
        hop(&mut notes, 57.0, -47.0, 0.75);
        hop(&mut notes, 57.0, dbfs, clarity);
        assert_eq!(notes.held, None);
    }
    hop(&mut notes, 57.0, -47.0, 0.75);
    assert_eq!(notes.held, None);
    hop(&mut notes, 57.0, -47.0, 0.75);
    assert_eq!(notes.held, Some(57));

    // A good hop interrupts even two consecutive bad ones.
    notes.observe(None, None, |_| false);
    hop(&mut notes, 57.0, -48.0, 0.75);
    assert_eq!(notes.held, Some(57));
    hop(&mut notes, 57.0, -61.0, 0.75);
    hop(&mut notes, 57.0, -48.0, 0.749);
    assert_eq!(notes.held, Some(57));
    hop(&mut notes, 57.0, -48.0, 0.75);
    notes.observe(None, None, |_| false);
    assert_eq!(notes.held, Some(57));
    hop(&mut notes, 57.0, -61.0, 0.75);
    assert_eq!(notes.held, Some(57));
    for _ in 0..11 {
        hop(&mut notes, 57.0, -48.0, 0.749);
        assert_eq!(notes.held, Some(57));
    }
    hop(&mut notes, 57.0, -48.0, 0.749);
    assert_eq!(notes.held, None);
    hop(&mut notes, 57.0, -57.0, 0.75);
    hop(&mut notes, 57.0, -57.0, 0.75);
    assert_eq!(notes.held, None);
}

#[test]
fn hum_note_edges_pitch_hysteresis_and_switch_agreement() {
    for direction in [-1.0, 1.0] {
        let mut notes = Notes::default();
        hop(&mut notes, 57.0, -30.0, 1.0);
        hop(&mut notes, 57.0, -30.0, 1.0);
        let boundary = 57.0 + direction * 0.65;
        let outside = 57.0 + direction * 0.651;
        let switched = if direction > 0.0 { 58 } else { 56 };
        for _ in 0..3 {
            hop(&mut notes, boundary, -30.0, 1.0);
        }
        assert_eq!(notes.held, Some(57));

        hop(&mut notes, outside, -42.0, 0.85);
        hop(&mut notes, boundary, -42.0, 0.85);
        hop(&mut notes, outside, -42.0, 0.85);
        hop(&mut notes, outside, -49.0, 0.85);
        hop(&mut notes, outside, -42.0, 0.85);
        // Same rounded pitch, but the estimate is still crossing a semitone.
        let moved = 57.0 + direction * 1.10;
        hop(&mut notes, moved, -42.0, 0.85);
        assert_eq!(notes.held, Some(57));
        hop(&mut notes, moved, -42.0, 0.85);
        assert_eq!(notes.held, Some(switched));
    }
}
