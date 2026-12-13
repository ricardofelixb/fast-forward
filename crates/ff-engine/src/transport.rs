use std::sync::atomic::{
    AtomicBool, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};

use ff_clap::BlockTime;
use ff_core::{LoopRegion, Project, Ticks};
use serde::{Deserialize, Serialize};

/// An action on the playhead, independent of the edit history.
#[derive(Clone, Copy, Debug)]
pub enum TransportCommand {
    /// Start or resume from the current beat.
    Play,
    /// Start from the insert marker if stopped.
    PlayFromMarker,
    /// Set the next start beat without moving the playhead.
    InsertMarker(Ticks),
    /// Release notes, or rewind when already stopped.
    Stop,
    /// Move the playhead to a beat.
    Seek(Ticks),
}

/// Loop settings in quarter-note beats.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Loop {
    /// Whether to wrap at `end`.
    pub on: bool,
    /// First beat of the loop.
    pub start: f64,
    /// Exclusive last beat.
    pub end: f64,
}

impl From<&LoopRegion> for Loop {
    fn from(region: &LoopRegion) -> Self {
        Self {
            on: region.enabled(),
            start: region.start().beats(),
            end: region.end().beats(),
        }
    }
}

/// Playback state in quarter-note beats and BPM.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct TransportStatus {
    /// Whether the playhead is moving.
    pub playing: bool,
    /// Beat of the next frame to be rendered.
    pub position: f64,
    /// Beat where a fresh playback starts.
    #[serde(default)]
    pub insert_marker: f64,
    /// Current tempo in BPM.
    pub tempo: f64,
    /// Configured loop.
    #[serde(rename = "loop")]
    pub loop_region: Loop,
}

#[derive(Debug, Default)]
pub(crate) struct Playhead {
    playing: AtomicBool,
    position: AtomicU64,
    insert_marker: AtomicU64,
    applied: AtomicU64,
    count_in_pulse: AtomicBool,
}

impl Playhead {
    pub(crate) fn read(&self, project: &Project) -> TransportStatus {
        TransportStatus {
            playing: self.playing.load(Relaxed),
            position: f64::from_bits(self.position.load(Relaxed)),
            insert_marker: f64::from_bits(self.insert_marker.load(Relaxed)),
            tempo: project.tempo(),
            loop_region: project.loop_region().into(),
        }
    }

    pub(crate) fn publish(&self, transport: &Transport, applied: u64, count_in_pulse: bool) {
        self.position.store(transport.beat().to_bits(), Relaxed);
        self.insert_marker
            .store(transport.insert_marker.beats().to_bits(), Relaxed);
        self.playing.store(transport.playing, Relaxed);
        self.count_in_pulse.store(count_in_pulse, Relaxed);
        self.applied.store(applied, Release);
    }

    pub(crate) fn count_in_pulse(&self) -> bool {
        self.count_in_pulse.load(Relaxed)
    }

    pub(crate) fn applied(&self) -> u64 {
        self.applied.load(Acquire)
    }
}

#[derive(Debug)]
pub(crate) struct Transport {
    pub(crate) clock: Clock,
    pub(crate) playing: bool,
    insert_marker: Ticks,
    region: Loop,
    loop_end: f64,
    pub(crate) frame: usize,
}

// Use an anchor plus an integer sample count rather than accumulating a beat
// delta. All callbacks use the same rounding as offline note scheduling.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Clock {
    origin: usize,
    beat: f64,
    seconds_per_beat: f64,
    rate: f64,
}

impl Clock {
    pub(crate) fn frame_at(self, beat: f64) -> f64 {
        self.origin as f64 + ((beat - self.beat) * self.seconds_per_beat * self.rate).round()
    }
}

impl Transport {
    pub(crate) fn new(project: &Project, rate: u32) -> Self {
        let mut transport = Self {
            clock: Clock {
                origin: 0,
                beat: 0.0,
                seconds_per_beat: 60.0 / project.tempo(),
                rate: f64::from(rate),
            },
            playing: false,
            insert_marker: Ticks::ZERO,
            region: project.loop_region().into(),
            loop_end: 0.0,
            frame: 0,
        };
        transport.update_loop_end();
        transport
    }

    // Round the anchor once in project coordinates, just as the offline mixer does.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded project frames saturate at usize bounds"
    )]
    pub(crate) fn project_frame(&self) -> usize {
        let anchor =
            (self.clock.beat * self.clock.seconds_per_beat * self.clock.rate).round() as usize;
        anchor.saturating_add(self.frame - self.clock.origin)
    }

    pub(crate) fn beat(&self) -> f64 {
        self.beat_at(self.frame)
    }

    pub(crate) fn count_in_clock(&self) -> Clock {
        Clock {
            origin: 0,
            beat: 0.0,
            ..self.clock
        }
    }

    fn beat_at(&self, frame: usize) -> f64 {
        self.clock.beat
            + (frame - self.clock.origin) as f64 / self.clock.rate / self.clock.seconds_per_beat
    }

    pub(crate) fn block_time(&self, frame: usize) -> BlockTime {
        BlockTime {
            frame,
            beat: if self.playing {
                self.beat_at(frame)
            } else {
                self.beat()
            },
            tempo: 60.0 / self.clock.seconds_per_beat,
            playing: self.playing,
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the loop boundary is rounded to an integer frame"
    )]
    pub(crate) fn span(&self, remaining: usize) -> usize {
        let len = remaining.min(ff_clap::BLOCK_FRAMES);
        if self.playing && self.region.on {
            // A loop shorter than one device sample still renders one frame per pass.
            len.min(((self.loop_end - self.frame as f64) as usize).max(1))
        } else {
            len
        }
    }

    pub(crate) fn heard_beat(&self, buffer: usize) -> f64 {
        let beat = self.beat();
        let floor = if self.region.on && beat >= self.region.start {
            self.region.start
        } else {
            0.0
        };
        (beat - buffer as f64 / self.clock.rate / self.clock.seconds_per_beat).max(floor)
    }

    pub(crate) fn tempo(&mut self, bpm: f64) {
        self.anchor(self.beat());
        self.clock.seconds_per_beat = 60.0 / bpm;
        self.update_loop_end();
    }

    pub(crate) fn set_loop(&mut self, region: Loop) {
        self.region = region;
        self.update_loop_end();
    }

    fn anchor(&mut self, beat: f64) {
        self.clock.origin = self.frame;
        self.clock.beat = beat;
        self.update_loop_end();
    }

    fn update_loop_end(&mut self) {
        self.loop_end = self.clock.frame_at(self.region.end);
    }

    /// Returns whether currently sounding notes must be released and the schedule reset.
    pub(crate) fn command(&mut self, command: TransportCommand) -> bool {
        match command {
            TransportCommand::Play => {
                self.update_loop_end();
                self.playing = true;
            }
            TransportCommand::PlayFromMarker => {
                if !self.playing {
                    self.playing = true;
                    let beat = self.insert_marker.beats();
                    if (beat - self.beat()).abs() > f64::EPSILON {
                        self.anchor(beat);
                        return true;
                    }
                    // The clock origin advanced while stopped, even though the beat did not.
                    self.update_loop_end();
                }
            }
            TransportCommand::InsertMarker(beat) => self.insert_marker = beat,
            TransportCommand::Stop => {
                let beat = if self.playing {
                    self.beat()
                } else if self.region.on {
                    self.region.start
                } else {
                    0.0
                };
                self.anchor(beat);
                self.playing = false;
                return true;
            }
            TransportCommand::Seek(beat) => {
                self.anchor(beat.beats());
                return true;
            }
        }
        false
    }

    pub(crate) fn wrap(&mut self) -> Option<f64> {
        if self.playing && self.region.on && self.frame as f64 >= self.loop_end {
            self.anchor(self.region.start);
            return Some(self.region.end);
        }
        None
    }

    pub(crate) fn advance(&mut self) {
        self.frame += 1;
        if !self.playing {
            self.clock.origin = self.frame;
        }
    }
}
