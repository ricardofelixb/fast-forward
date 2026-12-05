use std::sync::Arc;

use ff_core::{Note, Project, Track};

use crate::{Mixer, TrackMixer, voice::NoteOn};

#[derive(Debug)]
pub(crate) struct LiveSchedule {
    notes: Arc<Track>,
    next: usize,
}

impl Mixer {
    /// Prepares the mixer for an externally clocked live transport.
    pub fn live(project: &Project, rate: u32) -> Self {
        let mut mixer = Self::at_rate(project, rate, Some(0.0), None);
        for (voice, track) in mixer.tracks.iter_mut().zip(project.tracks()) {
            voice.live = Some(LiveSchedule {
                notes: Arc::clone(track),
                next: 0,
            });
        }
        mixer
    }

    /// Releases held notes before a stop or playhead jump.
    pub fn release_live(&mut self) {
        for track in &mut self.tracks {
            track.patch.release(self.frame);
        }
    }

    /// Repositions the note cursors and retimes any gates still held.
    pub fn position_live(&mut self, frame_at: impl Fn(f64) -> f64) {
        for track in &mut self.tracks {
            if let Some(live) = &mut track.live {
                live.next = live
                    .notes
                    .notes()
                    .partition_point(|note| frame_at(note.start().beats()) < self.frame as f64);
                track
                    .patch
                    .retime(self.frame, |beat| frame_index(frame_at(beat)));
            }
        }
    }

    /// Starts the notes due on the next frame, using a beat-to-frame conversion.
    pub fn schedule_live(&mut self, frame_at: impl Fn(f64) -> f64) {
        for track in &mut self.tracks {
            track.schedule(self.frame, &frame_at);
        }
    }
}

impl TrackMixer {
    fn schedule(&mut self, frame: usize, frame_at: impl Fn(f64) -> f64) {
        let Some(live) = &mut self.live else { return };
        while let Some(note) = live.notes.notes().get(live.next) {
            let start = frame_at(note.start().beats());
            if start > frame as f64 {
                break;
            }
            live.next += 1;
            if start >= frame as f64 {
                self.patch.trigger(note_on(note, frame, &frame_at), frame);
            }
        }
    }
}

fn note_on(note: &Note, frame: usize, frame_at: impl Fn(f64) -> f64) -> NoteOn {
    let end_beat = note.start().beats() + note.length().beats();
    let mut event = NoteOn::new(note, frame, frame_index(frame_at(end_beat)).max(frame));
    event.end_beat = Some(end_beat);
    event
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the clock rounds ahead of conversion; past frames saturate to zero"
)]
fn frame_index(frame: f64) -> usize {
    frame as usize
}
