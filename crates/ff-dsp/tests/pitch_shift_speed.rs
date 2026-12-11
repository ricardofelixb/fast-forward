//! Release budget for shifting a 30-second stereo clip.
#![forbid(unsafe_code)]

#[cfg(not(debug_assertions))]
use std::time::{Duration, Instant};

use ff_dsp::{Pcm, shift_pitch};

#[test]
fn shifts_thirty_seconds_of_stereo_noise_within_budget() {
    let rate = 48_000;
    let mut state = 42_u32;
    let mut noise = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f32::from(u16::try_from(state >> 16).expect("upper 16 bits")) / 32_768.0 - 1.0
    };
    let input = Pcm {
        rate,
        frames: (0..30 * rate).map(|_| [noise(), noise()]).collect(),
    };
    #[cfg(not(debug_assertions))]
    let start = Instant::now();
    let shifted = shift_pitch(&input, -185);
    #[cfg(not(debug_assertions))]
    {
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_secs(3),
            "pitch shift took {elapsed:?}"
        );
    }
    assert_eq!(shifted.rate, input.rate);
    assert_eq!(shifted.frames.len(), input.frames.len());
}
