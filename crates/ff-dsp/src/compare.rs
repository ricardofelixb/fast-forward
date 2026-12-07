use serde::{Deserialize, Serialize};

use crate::frames;

/// Sample comparison of two stereo files on the same beat grid.
#[derive(Debug, Deserialize, Serialize)]
pub struct Comparison {
    /// Whether both buffers have the same length and samples.
    pub identical: bool,
    /// Number of windows containing frames, including unchanged windows.
    pub windows: usize,
    /// Windows with unequal samples, in song order.
    pub changed: Vec<ChangedWindow>,
}

/// Levels for a window with at least one unequal sample.
#[derive(Debug, Deserialize, Serialize)]
pub struct ChangedWindow {
    /// Start at a song beat.
    pub from: f64,
    /// End at a song beat.
    pub to: f64,
    /// RMS of the first file in dBFS, or none for digital silence.
    pub a_rms_dbfs: Option<f64>,
    /// RMS of the second file in dBFS, or none for digital silence.
    pub b_rms_dbfs: Option<f64>,
    /// Second file's level minus the first's, or none if either is silent.
    pub level_change_db: Option<f64>,
    /// RMS of the difference in dBFS.
    pub residual_dbfs: f64,
}

/// Compares finite stereo samples at the same `rate`, padding with silence.
///
/// `from` labels frame zero; it does not skip audio. Each window boundary
/// rounds to the nearest frame, and windows with no frames are skipped.
///
/// # Panics
/// Panics unless `rate`, `tempo` and `window` are positive and finite and
/// `from` is nonnegative and finite.
pub fn compare_windows(
    a: &[[f32; 2]],
    b: &[[f32; 2]],
    rate: u32,
    tempo: f64,
    window: f64,
    from: f64,
) -> Comparison {
    assert!(
        rate > 0
            && tempo.is_finite()
            && tempo > 0.0
            && window.is_finite()
            && window > 0.0
            && from.is_finite()
            && from >= 0.0
    );
    let seconds_per_beat = 60.0 / tempo;
    let beat_per_frame = 1.0 / (seconds_per_beat * f64::from(rate));
    let length = a.len().max(b.len());
    let true_end = length as f64 * beat_per_frame;
    let mut comparison = Comparison {
        identical: a.len() == b.len(),
        windows: 0,
        changed: Vec::new(),
    };
    let mut start = 0;
    while start < length {
        let (left, right) = if window < beat_per_frame {
            // Skip empty windows. The interval that crosses the frame's
            // rounding midpoint is the one that gets the frame.
            let midpoint = (start as f64 + 0.5) * beat_per_frame;
            let remainder = midpoint % window;
            let right = if remainder > 0.0 {
                midpoint + (window - remainder)
            } else {
                midpoint
            };
            (right - window, right)
        } else {
            let index = comparison.windows;
            (index as f64 * window, (index + 1) as f64 * window)
        };
        let end = frames(right * seconds_per_beat, rate).clamp(start + 1, length);
        let to = if end == length { true_end } else { right };
        if let Some(changed) = compare_window(a, b, start..end, from + left, from + to) {
            comparison.changed.push(changed);
            comparison.identical = false;
        }
        comparison.windows += 1;
        start = end;
    }
    comparison
}

fn compare_window(
    a: &[[f32; 2]],
    b: &[[f32; 2]],
    frames: std::ops::Range<usize>,
    from: f64,
    to: f64,
) -> Option<ChangedWindow> {
    let samples = 2.0 * frames.len() as f64;
    let mut a_squares = 0.0;
    let mut b_squares = 0.0;
    let mut residual = 0.0;
    for frame in frames {
        let a = a.get(frame).copied().unwrap_or([0.0; 2]);
        let b = b.get(frame).copied().unwrap_or([0.0; 2]);
        for (a, b) in a.into_iter().zip(b) {
            let (a, b) = (f64::from(a), f64::from(b));
            a_squares += a * a;
            b_squares += b * b;
            residual += (b - a).powi(2);
        }
    }
    if residual == 0.0 {
        return None;
    }
    let dbfs = |squares: f64| 10.0 * (squares / samples).log10();
    let a_rms = (a_squares > 0.0).then(|| dbfs(a_squares));
    let b_rms = (b_squares > 0.0).then(|| dbfs(b_squares));
    Some(ChangedWindow {
        from,
        to,
        a_rms_dbfs: a_rms,
        b_rms_dbfs: b_rms,
        level_change_db: a_rms.zip(b_rms).map(|(a, b)| b - a),
        residual_dbfs: dbfs(residual),
    })
}
