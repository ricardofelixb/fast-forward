use crate::effects::Stereo;

/// The clip-relative swing map, in output frames before the warp.
pub(crate) struct SwingWarp {
    pub origin: f64,
    pub step: f64,
    pub delay: f64,
}

impl SwingWarp {
    fn map(&self, frame: f64, from_midpoint: f64, to_midpoint: f64) -> f64 {
        if frame <= self.origin {
            return frame;
        }
        let pair = self.step * 2.0;
        let within = (frame - self.origin) % pair;
        let mapped = if within <= from_midpoint {
            within * (to_midpoint / from_midpoint)
        } else {
            to_midpoint + (within - from_midpoint) * ((pair - to_midpoint) / (pair - from_midpoint))
        };
        frame - within + mapped
    }
}

/// Inverse warp used to place the vocoder's analysis windows. Near a sharp
/// attack, overlapping windows follow it at unit speed so they agree on where
/// to place it. They return to the continuous swing map between attacks.
pub(super) struct SwingAnalysis<'a> {
    warp: &'a SwingWarp,
    ratio: f64,
    anchors: Vec<Anchor>,
}

impl<'a> SwingAnalysis<'a> {
    pub(super) fn new(warp: &'a SwingWarp, input: &[Stereo], ratio: f64, window: usize) -> Self {
        let mut centres = attacks(input, window)
            .into_iter()
            .map(|frame| {
                let input = frame as f64;
                (
                    input,
                    warp.map(input * ratio, warp.step, warp.step + warp.delay),
                )
            })
            .peekable();
        let mut map = Self {
            warp,
            ratio,
            anchors: Vec::with_capacity(centres.len()),
        };
        let half = window as f64 / 2.0;
        let mut boundary = 0.0;
        while let Some((input, output)) = centres.next() {
            let start = (output - 3.0 * half).max(boundary);
            boundary = centres
                .peek()
                .map_or(f64::INFINITY, |&(_, next)| f64::midpoint(output, next));
            let end = (output + 3.0 * half).min(boundary);
            map.anchors.push(Anchor {
                input,
                output,
                before: Alignment::new(output - start, input - map.unanchored(start), half),
                after: Alignment::new(end - output, map.unanchored(end) - input, half),
            });
        }
        map
    }

    pub(super) fn min_ratio(&self) -> f64 {
        let min_ratio = self.ratio * (1.0 - self.warp.delay / self.warp.step);
        let fastest = self
            .anchors
            .iter()
            .fold(min_ratio.recip(), |fastest, anchor| {
                fastest
                    .max(1.0)
                    .max(anchor.before.speed)
                    .max(anchor.after.speed)
            });
        fastest.recip()
    }

    pub(super) fn input_frame(&self, frame: f64) -> f64 {
        let next = self.anchors.partition_point(|anchor| anchor.output < frame);
        if let Some(anchor) = self.anchors.get(next) {
            let distance = anchor.output - frame;
            if distance <= anchor.before.outer {
                return (anchor.input - anchor.before.input_distance(distance)).max(0.0);
            }
        }
        if let Some(anchor) = next.checked_sub(1).and_then(|i| self.anchors.get(i)) {
            let distance = frame - anchor.output;
            if distance <= anchor.after.outer {
                return anchor.input + anchor.after.input_distance(distance);
            }
        }
        self.unanchored(frame)
    }

    fn unanchored(&self, frame: f64) -> f64 {
        let warp = self.warp;
        warp.map(frame, warp.step + warp.delay, warp.step) / self.ratio
    }
}

struct Anchor {
    input: f64,
    output: f64,
    before: Alignment,
    after: Alignment,
}

struct Alignment {
    outer: f64,
    inner: f64,
    speed: f64,
}

impl Alignment {
    fn new(outer: f64, input_span: f64, half_window: f64) -> Self {
        // Leave room to reconnect to the base warp without reading backwards,
        // even when two attacks are close or the material is heavily stretched.
        let inner = half_window.min(0.75 * outer.min(input_span.max(0.0)));
        let speed = if outer > 0.0 {
            (input_span - inner).max(0.0) / (outer - inner)
        } else {
            1.0
        };
        Self {
            outer,
            inner,
            speed,
        }
    }

    fn input_distance(&self, distance: f64) -> f64 {
        distance.min(self.inner) + (distance - self.inner).max(0.0) * self.speed
    }
}

fn attacks(input: &[Stereo], window: usize) -> Vec<usize> {
    let mut peak = [0.0_f32; 2];
    for &[left, right] in input {
        peak[0] = peak[0].max(left.abs());
        peak[1] = peak[1].max(right.abs());
    }
    let mut centres = Vec::new();
    let mut baseline = [0.0_f32; 2];
    let mut previous = [0.0; 2];
    let mut before = [0.0; 2];
    // Average over roughly one quarter window, not a fixed number of samples.
    let follow = 4.0 / window as f32;
    for (i, &frame) in input.iter().enumerate() {
        let mut attack = false;
        for ch in 0..2 {
            // Second differences discount bass and slow gain changes. Compare
            // to both the recent baseline and a floor relative to the clip's peak.
            let sharp = (frame[ch] - 2.0 * previous[ch] + before[ch]).abs();
            attack |= sharp > (12.0 * baseline[ch]).max(0.005 * peak[ch]);
            baseline[ch] += follow * (sharp - baseline[ch]);
        }
        if attack && centres.last().is_none_or(|&last| i - last >= window / 4) {
            centres.push(i);
        }
        before = previous;
        previous = frame;
    }
    centres
}
