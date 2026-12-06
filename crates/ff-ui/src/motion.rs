//! Time-based cues for changes between published session snapshots.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use egui::{Color32, Context};
use ff_core::{Project, Track};
use ff_engine::Status;

use crate::Palette;

const HOLD: f64 = 0.4;
const LIFETIME: f64 = 0.6;
const FADE: f64 = 0.2;
const ANIMATION_FRAME: Duration = Duration::from_millis(16);

#[derive(Debug, Default)]
pub(crate) struct Motion {
    baseline: Option<Baseline>,
    edits: BTreeMap<String, f64>,
    now: f64,
    recording_since: Option<f64>,
}

#[derive(Debug)]
struct Baseline {
    project: Arc<Project>,
    path: Option<PathBuf>,
    revision: u64,
}

impl Motion {
    pub(crate) fn frame(&mut self, now: f64) {
        self.now = now;
        self.edits.retain(|_, start| now < *start + LIFETIME);
    }

    pub(crate) fn is_current(&self, project: &Arc<Project>) -> bool {
        self.baseline
            .as_ref()
            .is_some_and(|baseline| Arc::ptr_eq(&baseline.project, project))
    }

    pub(crate) fn is_revision(&self, revision: u64) -> bool {
        self.baseline
            .as_ref()
            .is_some_and(|baseline| baseline.revision == revision)
    }

    pub(crate) fn observe(&mut self, project: Arc<Project>, status: &Status) {
        if self.is_current(&project) {
            return;
        }
        self.advance(project, status, false, false);
    }

    pub(crate) fn accept_local(&mut self, project: Arc<Project>, status: &Status, open: bool) {
        self.advance(project, status, true, open);
    }

    fn advance(&mut self, project: Arc<Project>, status: &Status, local: bool, open: bool) {
        let next = Baseline {
            project,
            path: status.project_path.clone(),
            revision: status.revision,
        };
        if let Some(previous) = &self.baseline {
            let old = previous.project.tracks();
            let new = next.project.tracks();
            // Save and transport commands can publish a new Project with the same tracks.
            let tracks_changed =
                old.len() != new.len() || !old.iter().zip(new).all(|(a, b)| Arc::ptr_eq(a, b));
            if open
                || (!local
                    && (next.revision == 0 || (previous.path != next.path && tracks_changed)))
            {
                self.edits.clear();
            } else if tracks_changed {
                Self::compare_clips(&mut self.edits, old, new, (!local).then_some(self.now));
            }
        }
        self.baseline = Some(next);
    }

    fn compare_clips(
        edits: &mut BTreeMap<String, f64>,
        old: &[Arc<Track>],
        new: &[Arc<Track>],
        flash_at: Option<f64>,
    ) {
        let new_tracks: BTreeMap<_, _> = new.iter().map(|track| (track.id(), track)).collect();
        let mut same = BTreeSet::new();
        let mut previous_clips = BTreeMap::new();
        for track in old {
            let id = track.id();
            if new_tracks
                .get(id)
                .is_some_and(|next| Arc::ptr_eq(track, next))
            {
                same.insert(id);
            } else {
                previous_clips.extend(track.clips().iter().map(|clip| (clip.id(), (id, clip))));
            }
        }
        for track in new.iter().filter(|track| !same.contains(track.id())) {
            for clip in track.clips() {
                let previous = previous_clips.remove(clip.id());
                if let Some(now) = flash_at
                    && previous != Some((track.id(), clip))
                {
                    edits.insert(clip.id().to_owned(), now);
                }
            }
        }
        for deleted in previous_clips.keys() {
            edits.remove(*deleted);
        }
    }

    pub(crate) fn recording_colour(
        &mut self,
        ctx: &Context,
        recording: bool,
        palette: &Palette,
    ) -> Color32 {
        if !recording {
            self.recording_since = None;
            return palette.red;
        }
        let start = *self.recording_since.get_or_insert(self.now);
        let phase = (self.now - start) % 1.0;
        let share = if phase < 0.3 {
            ctx.request_repaint_after(delay(0.3 - phase));
            1.0
        } else if phase < 0.5 {
            ctx.request_repaint_after(ANIMATION_FRAME);
            0.75 + 0.25 * remaining((phase - 0.3) / 0.2)
        } else if phase < 0.8 {
            ctx.request_repaint_after(delay(0.8 - phase));
            0.75
        } else {
            ctx.request_repaint_after(ANIMATION_FRAME);
            1.0 - 0.25 * remaining((phase - 0.8) / 0.2)
        };
        palette.mix(palette.red, share)
    }

    /// Ask for another frame only when a cue is actually painted.
    pub(crate) fn outline(&self, ctx: &Context, clip: &str, cyan: Color32) -> Option<Color32> {
        let start = self.edits.get(clip)?;
        let fade = start + HOLD;
        if self.now < fade {
            ctx.request_repaint_after(delay(fade - self.now));
            Some(cyan)
        } else {
            let left = start + LIFETIME - self.now;
            ctx.request_repaint_after(ANIMATION_FRAME.min(delay(left)));
            Some(cyan.gamma_multiply(remaining(1.0 - left / FADE)))
        }
    }
}

// egui schedules an extra repaint for zero delays.
fn delay(seconds: f64) -> Duration {
    Duration::from_secs_f64(seconds).max(Duration::from_nanos(1))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a unit fraction is sufficient for color"
)]
fn remaining(progress: f64) -> f32 {
    (1.0 - progress).powi(2) as f32
}
