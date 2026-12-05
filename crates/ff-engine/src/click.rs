use crate::transport::Transport;

const LEVEL: f64 = 0.251_188_643_150_958; // -12 dBFS

#[derive(Debug)]
pub(crate) struct Click {
    pub(crate) on: bool,
    rate: f64,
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
            on: false,
            rate: f64::from(rate),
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

    #[expect(clippy::cast_possible_truncation, reason = "live samples use f32")]
    pub(crate) fn mix(&mut self, transport: &Transport, frame: &mut [f32; 2]) {
        if !self.on || !transport.playing {
            return;
        }
        if transport.frame as f64 >= self.next_frame {
            let hz = if self.beat.rem_euclid(4.0) < 1.0 {
                1500.0
            } else {
                1000.0
            };
            self.step = std::f64::consts::TAU * hz / self.rate;
            self.age = 0;
            self.beat += 1.0;
            self.next_frame = transport.clock.frame_at(self.beat);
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
