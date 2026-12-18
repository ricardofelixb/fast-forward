use std::{
    path::PathBuf,
    sync::{Arc, Weak, mpsc},
    thread,
};

use ff_core::{AbSide, Clip, CommandError, Document, Project, Ticks};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Assignments, RequestError, Session, prepare_snapshot, query};
use crate::history::{Ab, Stamp};

#[cfg(test)]
mod tests;

pub(super) const RESOLVE_HINT: &str =
    "Run fast-forward ab keep or fast-forward ab discard before saving.";

/// The title, audition side and loudness matching of an open comparison.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct AbStatus {
    /// Title of the proposed edits.
    pub title: String,
    /// Project version being auditioned.
    pub side: AbSide,
    /// Whether B's live output is loudness-matched to A.
    #[serde(default)]
    pub loudness_match: bool,
    /// The current side's target output trim in dB, or `None` with matching off.
    #[serde(default)]
    pub match_gain_db: Option<f64>,
}

#[derive(Debug)]
pub(super) struct AbComparison {
    status: AbStatus,
    was_dirty: bool,
    base_revision: u64,
    measured: Option<(MatchKey, f64)>,
    pending: Option<Arc<MatchKey>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct MatchKey {
    revision: u64,
    window: (Ticks, Ticks),
}

// One render per session, even across comparison changes. Only the comparison
// owns a strong reference, so replacing its pending request cancels the job.
#[derive(Debug)]
pub(super) struct MatchJob {
    request: Weak<MatchKey>,
    result: mpsc::Receiver<f64>,
}

impl MatchJob {
    fn start(key: &Arc<MatchKey>, document: &Document, path: Option<PathBuf>) -> Self {
        let a = original(document).clone();
        let b = document.project().clone();
        let (from, to) = key.window;
        let request = Arc::downgrade(key);
        let (send, result) = mpsc::channel();
        // Never join on shutdown. A failed spawn disconnects the result channel.
        let _worker = thread::Builder::new()
            .name("ff-ab-match".into())
            .spawn(move || {
                let current = || request.strong_count() != 0;
                let level = |project| query::mix_lufs(project, path.as_deref(), from, to, current);
                let trim = level(&a).and_then(|a| level(&b).map(|b| (a - b).clamp(-12.0, 12.0)));
                #[cfg(test)]
                tests::pause_measurement();
                let _sent = send.send(trim.unwrap_or(0.0));
            });
        Self {
            request: Arc::downgrade(key),
            result,
        }
    }
}

impl AbComparison {
    fn refresh_gain(&mut self) {
        self.status.match_gain_db = self
            .status
            .loudness_match
            .then_some(match self.status.side {
                AbSide::A => 0.0,
                AbSide::B => self.measured.map_or(0.0, |(_, db)| db),
            });
    }
}

pub(super) fn audition_project<'a>(
    document: &'a Document,
    ab: Option<&AbComparison>,
) -> &'a Project {
    if ab.is_some_and(|ab| ab.status.side == AbSide::A) {
        original(document)
    } else {
        document.project()
    }
}

impl Session {
    pub(super) fn ab_status(&self) -> Option<&AbStatus> {
        self.ab.as_ref().map(|ab| &ab.status)
    }

    pub(super) fn playback_stamp(&self) -> Stamp {
        let revision = self
            .ab
            .as_ref()
            .filter(|ab| ab.status.side == AbSide::A)
            .map_or_else(|| self.document.revision(), |ab| ab.base_revision);
        Stamp {
            revision,
            ab: self.ab_status().map(|ab| Ab {
                side: ab.side,
                match_gain_db: ab.match_gain_db,
            }),
        }
    }

    pub(super) fn ab_reply(&self) -> Value {
        self.ab_status().map_or_else(
            || json!({"active":false,"title":null,"side":null,"loudness_match":false,"match_gain_db":null}),
            |ab| json!({"active":true,"title":ab.title,"side":ab.side,
                "loudness_match":ab.loudness_match,"match_gain_db":ab.match_gain_db}),
        )
    }

    pub(super) fn ab_start(&mut self, title: Option<String>) -> Result<Value, RequestError> {
        if self.ab.is_some() {
            self.audition(AbSide::B)?;
            if let Some((ab, title)) = self.ab.as_mut().zip(title) {
                ab.status.title = title;
            }
        } else {
            let title = title.ok_or_else(|| {
                CommandError::new(
                    "ab_title",
                    "a new comparison needs a title.",
                    "Run fast-forward ab start <title>.",
                )
            })?;
            self.finish_recording()?;
            let was_dirty = self.dirty();
            let captures = self
                .engine
                .capture_plugins(self.document.project(), |_, _, _| true)?;
            self.preserve_captures(&captures);
            self.engine.acknowledge_plugins(&captures);
            self.document.begin_comparison();
            self.ab = Some(AbComparison {
                status: AbStatus {
                    title,
                    side: AbSide::B,
                    loudness_match: false,
                    match_gain_db: None,
                },
                was_dirty,
                base_revision: self.document.revision(),
                measured: None,
                pending: None,
            });
            self.apply_ab_trim();
        }
        Ok(self.ab_reply())
    }

    pub(super) fn ab_switch(&mut self, side: Option<AbSide>) -> Result<Value, RequestError> {
        let current = self.ab_status().ok_or_else(no_comparison)?.side;
        self.audition(side.unwrap_or_else(|| current.other()))?;
        Ok(self.ab_reply())
    }

    pub(super) fn audition(&mut self, side: AbSide) -> Result<(), RequestError> {
        if self.ab_status().is_some_and(|ab| ab.side != side) {
            let revision = self.document.revision();
            self.finish_recording()?;
            let captured = self.capture_ab_plugin_edits()?;
            self.switch_audition(side, false)?;
            if captured || revision != self.document.revision() {
                self.refresh_ab_match();
            }
        }
        Ok(())
    }

    fn switch_audition(&mut self, side: AbSide, discard: bool) -> Result<(), CommandError> {
        let Some(ab) = self
            .ab
            .as_mut()
            .filter(|ab| discard || ab.status.side != side)
        else {
            return Ok(());
        };
        let before = audition_project(&self.document, Some(ab));
        let after = match side {
            AbSide::A => original(&self.document),
            AbSide::B => self.document.project(),
        };
        let mut assignments = Assignments::new();
        prepare_snapshot(&mut self.engine, before, after, &mut assignments, discard)?;
        ab.status.side = side;
        ab.refresh_gain();
        let stamp = self.playback_stamp();
        self.engine.update_prepared(after, assignments, stamp);
        Ok(())
    }

    pub(super) fn ab_match(&mut self, on: Option<bool>) -> Result<Value, RequestError> {
        let ab = self.ab.as_mut().ok_or_else(no_comparison)?;
        ab.status.loudness_match = on.unwrap_or(!ab.status.loudness_match);
        if ab.status.loudness_match {
            self.refresh_ab_match();
        } else {
            ab.pending = None;
            self.apply_ab_trim();
        }
        Ok(self.ab_reply())
    }

    pub(super) fn refresh_ab_match(&mut self) {
        let Some(ab) = self.ab.as_mut().filter(|ab| ab.status.loudness_match) else {
            return;
        };
        let a = original(&self.document);
        let b = self.document.project();
        let active = if ab.status.side == AbSide::A { a } else { b };
        let position = self.engine.status().position;
        if let Some(window) = match_window(a, b, active, position) {
            let key = MatchKey {
                revision: self.document.revision(),
                window,
            };
            if ab.measured.is_some_and(|(measured, _)| measured == key) {
                ab.pending = None;
            } else if ab.pending.as_deref() != Some(&key) {
                // Keep the applied trim during edits, but don't bring back an
                // obsolete trim when switching Match back on.
                if ab.status.match_gain_db.is_none() {
                    ab.measured = None;
                }
                ab.pending = Some(Arc::new(key));
            }
        } else {
            ab.measured = None;
            ab.pending = None;
        }
        self.apply_ab_trim();
    }

    pub(super) fn poll_ab_match(&mut self) -> bool {
        if let Some(job) = &self.match_job {
            let db = match job.result.try_recv() {
                Ok(db) => db,
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(mpsc::TryRecvError::Disconnected) => 0.0,
            };
            let current = job.request.upgrade();
            self.match_job = None;
            if let Some((ab, key)) = self.ab.as_mut().zip(current) {
                ab.pending = None;
                ab.measured = Some((*key, db));
                self.apply_ab_trim();
                return true;
            }
        }

        // Defer cloning until the worker is free. A burst of edits replaces
        // just the requested revision and window, not a queue of projects.
        let Some(key) = self.ab.as_ref().and_then(|ab| ab.pending.as_ref()) else {
            return false;
        };
        self.match_job = Some(MatchJob::start(
            key,
            &self.document,
            self.project_path.clone(),
        ));
        false
    }

    fn apply_ab_trim(&mut self) {
        if let Some(ab) = &mut self.ab {
            ab.refresh_gain();
        }
        self.engine.set_playback_stamp(self.playback_stamp());
    }

    pub(super) fn ab_finish(&mut self, keep: bool) -> Result<Value, RequestError> {
        if self.ab.is_none() {
            return Err(no_comparison().into());
        }
        self.finish_recording()?;
        if keep {
            self.capture_ab_plugin_edits()?;
        }
        self.switch_audition(if keep { AbSide::B } else { AbSide::A }, !keep)?;
        self.close_ab(keep);
        Ok(self.ab_reply())
    }

    pub(super) fn close_ab(&mut self, keep: bool) {
        if let Some(ab) = self.ab.take()
            && !self.document.finish_comparison(keep)
        {
            self.saved_revision = (!ab.was_dirty).then(|| self.document.revision());
        }
        self.apply_ab_trim();
    }

    pub(super) fn guard_ab_save(&self) -> Result<(), CommandError> {
        if self.ab.is_some() {
            return Err(CommandError::new(
                "ab_open",
                "cannot save while an A/B comparison is open.",
                RESOLVE_HINT,
            ));
        }
        Ok(())
    }

    pub(super) fn poll_ab_plugin_edits(&mut self) -> Result<bool, RequestError> {
        let project = audition_project(&self.document, self.ab.as_ref());
        if self.ab.is_some() && self.engine.plugins_dirty(project) {
            let changed = self.capture_ab_plugin_edits()?;
            if changed {
                self.refresh_ab_match();
                self.project_changed(false);
            }
            Ok(changed)
        } else {
            Ok(false)
        }
    }

    fn capture_ab_plugin_edits(&mut self) -> Result<bool, CommandError> {
        let ab = self.ab.as_mut().expect("called only during a comparison");
        let before = audition_project(&self.document, Some(ab));
        let captures = self.engine.capture_plugins(before, |_, _, _| true)?;
        let edits: Vec<_> = captures
            .iter()
            .filter_map(|capture| {
                let bytes = capture
                    .state
                    .bytes
                    .as_ref()
                    .filter(|bytes| capture.sound.state() != Some(bytes))?;
                Some((
                    capture.key.clone(),
                    capture.sound.clone(),
                    Arc::clone(bytes),
                ))
            })
            .collect();
        if edits.is_empty() {
            self.engine.acknowledge_plugins(&captures);
            return Ok(false);
        }
        let mut assignments = Assignments::new();
        let engine = &mut self.engine;
        let listening_to_a = ab.status.side == AbSide::A;
        let base = listening_to_a.then(|| original(&self.document).clone());
        let changed = self.document.edit_clap_states(edits, |target| {
            if let Some(base) = &base {
                prepare_snapshot(engine, base, target, &mut assignments, false)?;
            }
            Ok(())
        })?;
        if !changed && listening_to_a {
            self.switch_audition(AbSide::B, false)?;
            return Ok(true);
        }
        let project = self.document.project();
        if !listening_to_a {
            for capture in &captures {
                if let Some(sound) = project.clap_sound_for_key(&capture.key) {
                    engine.record_applied_state(capture, sound, capture.state.generation);
                }
            }
        }
        ab.status.side = AbSide::B;
        ab.refresh_gain();
        let stamp = self.playback_stamp();
        self.engine.update_prepared(project, assignments, stamp);
        Ok(changed)
    }
}

fn match_window(
    a: &Project,
    b: &Project,
    active: &Project,
    position: f64,
) -> Option<(Ticks, Ticks)> {
    const WINDOW_BEATS: f64 = 32.0;
    let region = active.loop_region();
    if region.enabled()
        && (region.end().beats() - region.start().beats()) * 60.0 / active.tempo() >= 0.4
    {
        return Some((region.start(), region.end()));
    }
    let end = [a, b]
        .into_iter()
        .flat_map(Project::tracks)
        .flat_map(|track| track.clips())
        .map(Clip::end)
        .max()?;
    let end_beats = end.beats();
    if end_beats <= WINDOW_BEATS {
        return Some((Ticks::ZERO, end));
    }
    let from = Ticks::try_from(position.clamp(0.0, end_beats)).ok()?;
    let to = if position + WINDOW_BEATS >= end_beats {
        end
    } else {
        Ticks::try_from(from.beats() + WINDOW_BEATS).ok()?
    };
    (from < to).then_some((from, to))
}

fn original(document: &Document) -> &Project {
    document
        .comparison_base()
        .expect("the open comparison has an original")
}

fn no_comparison() -> CommandError {
    CommandError::new(
        "ab_inactive",
        "no A/B comparison is open.",
        "Run fast-forward ab start <title> first.",
    )
}
