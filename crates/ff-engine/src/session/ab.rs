use std::sync::Arc;

use ff_core::{AbSide, CommandError, Document, Project};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Assignments, RequestError, Session, prepare_snapshot};

pub(super) const RESOLVE_HINT: &str =
    "Run fast-forward ab keep or fast-forward ab discard before saving.";

/// The title and audition side of an open comparison.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct AbStatus {
    /// Title of the proposed edits.
    pub title: String,
    /// Project version being auditioned.
    pub side: AbSide,
}

#[derive(Debug)]
pub(super) struct AbComparison {
    status: AbStatus,
    was_dirty: bool,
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

    pub(super) fn ab_reply(&self) -> Value {
        self.ab_status().map_or_else(
            || json!({"active":false,"title":null,"side":null}),
            |ab| json!({"active":true,"title":ab.title,"side":ab.side}),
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
                },
                was_dirty,
            });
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
            self.finish_recording()?;
            self.capture_ab_plugin_edits()?;
            self.switch_audition(side, false)?;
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
        self.engine.update_prepared(after, assignments);
        ab.status.side = side;
        Ok(())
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
        engine.update_prepared(project, assignments);
        ab.status.side = AbSide::B;
        Ok(changed)
    }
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
