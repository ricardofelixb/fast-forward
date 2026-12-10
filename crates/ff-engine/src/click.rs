use crate::transport::{Clock, Transport};

const LEVEL: f64 = 0.251_188_643_150_958; // -12 dBFS

#[derive(Debug)]
pub(crate) struct Click {
    rate: u32,
    duration: u32,
    age: u32,
    step: f64,
    beat: f64,
    next_frame: f64,
}

impl Click {
    pub(crate) fn new(rate: u32) -> Self {
        let duration = rate.div_ceil(50);
        Self {
            rate,
            duration,
            age: duration,
            step: 0.0,
            beat: 0.0,
            next_frame: 0.0,
        }
    }

    pub(crate) fn silence(&mut self) {
        self.age = self.duration;
    }

    pub(crate) fn sync(&mut self, transport: &Transport) {
        let beat = transport.beat().floor();
        self.beat = if transport.clock.frame_at(beat) < transport.frame as f64 {
            beat + 1.0
        } else {
            beat
        };
        self.next_frame = transport.clock.frame_at(self.beat);
    }

    pub(crate) fn count_in(&self, clock: Clock) -> CountIn {
        CountIn::new(self.rate, clock)
    }

    #[expect(clippy::cast_possible_truncation, reason = "live samples use f32")]
    pub(crate) fn mix(&mut self, clock: Clock, at: usize, frame: &mut [f32; 2]) {
        if at as f64 >= self.next_frame {
            let hz = if self.beat.rem_euclid(4.0) < 1.0 {
                1500.0
            } else {
                1000.0
            };
            self.step = std::f64::consts::TAU * hz / f64::from(self.rate);
            self.age = 0;
            self.beat += 1.0;
            self.next_frame = clock.frame_at(self.beat);
        }
        if self.age < self.duration {
            let sample = ((f64::from(self.age) * self.step).sin() * LEVEL) as f32;
            self.age += 1;
            for channel in frame {
                *channel += sample;
            }
        }
    }
}

/// A four-beat clock independent of the held playhead.
#[derive(Debug)]
pub(crate) struct CountIn {
    click: Click,
    clock: Clock,
    elapsed: usize,
    end: usize,
}

impl CountIn {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a four-beat bar is a positive whole frame count"
    )]
    fn new(rate: u32, clock: Clock) -> Self {
        Self {
            click: Click::new(rate),
            clock,
            elapsed: 0,
            end: (clock.frame_at(4.0) as usize).max(1),
        }
    }

    pub(crate) fn span(&self, len: usize) -> usize {
        len.min(self.end - self.elapsed)
    }

    pub(crate) fn mix(&mut self, frame: &mut [f32; 2]) {
        self.click.mix(self.clock, self.elapsed, frame);
        self.elapsed += 1;
    }

    pub(crate) fn finished(&self) -> bool {
        self.elapsed == self.end
    }

    pub(crate) fn pulse(&self) -> bool {
        // The LED stays bright for the first half of each counted beat.
        (self.elapsed as f64) < self.clock.frame_at(self.click.beat - 0.5)
    }
}
