#![warn(clippy::wildcard_enum_match_arm)]

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, VecDeque},
    mem,
    path::Path,
    sync::Arc,
};

use serde::{Serialize, Serializer};

use super::{
    AudioClip, ClapSound, ClapTargetKey, Clip, Lane, Note, Project, Track, TrackIdentity,
    TrackKind, TrackSound, clip::bar_end, split_param_target,
};
use crate::{
    CLIP_LOOPS, Command, Pitch, Root, Round, Scale, Ticks, patch::parse_kind, pitch_name,
    registry::check_range,
};

use super::timing::{editable_range, nearest_grid, nearest_swing, percent_ratio, swing_delay};

/// The result of a successful edit.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Outcome {
    /// A track was created.
    Track {
        /// The new track's ID.
        track: String,
    },
    /// A track insert was created.
    Insert {
        /// The owner track's ID.
        track: String,
        /// The new insert's ID.
        insert: String,
    },
    /// A track's automation was edited.
    Automation {
        /// The edited track's ID.
        track: String,
        /// The lane after the edit, or none if it was removed.
        lane: Option<Lane>,
    },
    /// A return was created.
    Return {
        /// The new return's ID.
        #[serde(rename = "return")]
        ret: String,
    },
    /// A CLAP return effect was created.
    ReturnEffect {
        /// The owner return's ID.
        #[serde(rename = "return")]
        ret: String,
        /// The new effect's ID.
        effect: String,
    },
    /// A CLAP master effect was created.
    MasterEffect {
        /// The new effect's ID.
        effect: String,
    },
    /// A clip was created.
    Clip {
        /// The new clip's ID.
        clip: String,
    },
    /// A clip was split into two clips on the same track.
    ClipSplit {
        /// The retained clip ID, before the cut.
        left: String,
        /// The new clip ID, from the cut onwards.
        right: String,
    },
    /// An audio file was imported as a clip.
    AudioImport {
        /// The audio track's ID.
        track: String,
        /// The new clip's ID.
        clip: String,
        /// The project-relative media path.
        file: String,
        /// The source duration.
        seconds: f64,
    },
    /// A sampler's recording was assigned.
    SampleSet {
        /// The project patch name.
        patch: String,
        /// The sampler block ID.
        block: String,
        /// The stored sample reference.
        sample: String,
    },
    /// The CLAP host's reply after editing an instrument's state.
    ClapEdit(serde_json::Value),
    /// A note was created.
    Note {
        /// The new note's ID.
        note: String,
    },
    /// A selection of notes was copied.
    Notes {
        /// The copies' IDs in source note order.
        notes: Vec<String>,
    },
    /// The project tempo was set.
    Tempo {
        /// The new tempo in beats per minute.
        tempo: f64,
    },
    /// The song scale changed.
    Scale {
        /// The new scale, or none if it was cleared.
        #[serde(serialize_with = "scale_reply")]
        scale: Option<Scale>,
    },
    /// An audio clip was compared with the song root and shifted if needed.
    ScaleMatch {
        /// The audio clip's ID.
        clip: String,
        /// The detected key before applying the shift.
        detected: Scale,
        /// The song's spelled root.
        target_root: Root,
        /// The song root and mode, for display alongside the detected key.
        target_scale: String,
        /// The relative change in cents.
        delta_cents: i32,
        /// The resulting absolute clip pitch in cents.
        pitch_cents: i32,
        /// True if the clip needed no correction.
        already_matched: bool,
    },
    /// A measured pitch was compared with a target note and adjusted if needed.
    Tune {
        /// The track or audio clip ID.
        target: String,
        /// The pad's receive note, if tuning a kit pad.
        #[serde(skip_serializing_if = "Option::is_none")]
        pad: Option<String>,
        /// The measured pitch and the applied setting.
        #[serde(flatten)]
        tune: PreparedTune,
        /// True if the measured pitch already met the tolerance.
        already_tuned: bool,
    },
    /// Off-scale notes were snapped on one track.
    ScaleFix {
        /// The edited track's ID.
        track: String,
        /// The direction used for ties.
        round: Round,
        /// Pitch changes in song order.
        fixed: Vec<SnappedNote>,
        /// Selected note IDs that were already in scale.
        kept: Vec<String>,
    },
    /// An edit without a command-specific reply.
    Changed {
        /// The command that applied.
        command: &'static str,
    },
    /// A batch of edits applied as one step.
    Batch {
        /// Number of edits applied.
        applied: usize,
    },
}

impl Outcome {
    fn changes_project(&self) -> bool {
        !matches!(
            self,
            Self::ScaleMatch {
                already_matched: true,
                ..
            } | Self::Tune {
                already_tuned: true,
                ..
            }
        )
    }
}

/// A tune edit computed from a probe of the staged project, never from wire input.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PreparedTune {
    /// The measured frequency before tuning.
    pub from_hz: f64,
    /// The resolved destination note name, including its octave.
    pub to_note: String,
    /// The applied correction in cents, or zero for a no-op.
    pub delta_cents: i32,
    /// The final absolute setting.
    #[serde(flatten)]
    pub setting: TuneSetting,
}

/// The setting and owning project object selected during tune preparation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum TuneSetting {
    /// Absolute clip shift, in cents.
    Clip {
        /// The new shift.
        pitch_cents: i32,
    },
    /// Forwarded MIDI pitch of an existing pad.
    Pad {
        /// The kit to edit.
        #[serde(skip)]
        kit: String,
        /// The new forwarded pitch.
        pad_pitch: Pitch,
    },
    /// The sampler's root key, as a MIDI note number.
    Sampler {
        /// The patch to edit.
        #[serde(skip)]
        patch: String,
        /// The sampler block to edit.
        #[serde(skip)]
        block: String,
        /// The new key.
        sampler_key: Pitch,
    },
}

/// A note's change in pitch after a scale fix.
#[derive(Debug, Serialize)]
pub struct SnappedNote {
    note: String,
    from: String,
    to: String,
}

#[expect(
    clippy::ref_option,
    clippy::trivially_copy_pass_by_ref,
    reason = "serde serialize_with borrows the field as declared"
)]
fn scale_reply<S: Serializer>(scale: &Option<Scale>, serializer: S) -> Result<S::Ok, S::Error> {
    scale
        .map(|scale| {
            serde_json::json!({
                "root": scale.root,
                "mode": scale.mode,
                "name": scale.to_string(),
                "notes": scale.sharp_notes().collect::<Vec<_>>(),
            })
        })
        .serialize(serializer)
}

#[derive(Clone, Copy)]
enum LaneResponse {
    Include,
    Skip,
}

/// An edit that was rejected without changing the project.
#[derive(Debug, Serialize, thiserror::Error)]
#[error("{message}")]
pub struct CommandError {
    code: &'static str,
    message: String,
    hint: Cow<'static, str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<serde_json::Value>,
}

impl CommandError {
    /// Creates a command error with a machine-readable code and a corrective hint.
    pub fn new(
        code: &'static str,
        message: impl Into<String>,
        hint: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            hint: hint.into(),
            details: None,
        }
    }

    /// Attaches machine-readable details to the error.
    #[must_use]
    pub fn with_details(mut self, details: serde_json::Value) -> Self {
        self.details = Some(details);
        self
    }

    /// Returns the machine-readable details, if any.
    pub fn details(&self) -> Option<&serde_json::Value> {
        self.details.as_ref()
    }

    /// Reports a failed import using the existing patch file error code.
    pub fn patch_file(file: &Path, message: &str) -> Self {
        Self::new(
            "patch_file",
            format!("cannot import {}: {message}", file.display()),
            "Pass a version 1 file created by fast-forward patch export.",
        )
    }

    /// Adds source-line context without changing the error code or hint.
    #[must_use]
    pub fn at_line(mut self, line: usize, command: &str) -> Self {
        self.message = format!("line {line} ({command}): {}", self.message);
        self
    }

    /// Returns the machine-readable error code.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// Returns an explanation of what went wrong.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Returns a suggestion for correcting the edit.
    pub fn hint(&self) -> &str {
        &self.hint
    }
}

/// Identifies edits from one interaction. Callers must use a fresh ID for each gesture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GestureId(pub u64);

/// Owns the project and its in-memory edit history.
#[derive(Debug)]
pub struct Document {
    project: Project,
    // Undo restores snapshots, but don't reuse abandoned note or insert IDs in this session.
    next_note: u64,
    next_insert: u64,
    revision: u64,
    last_gesture: Option<GestureId>,
    undo: VecDeque<Project>,
    redo: Vec<Project>,
    comparison: Option<Comparison>,
}

#[derive(Debug)]
struct Comparison {
    original: Project,
    undo: VecDeque<Project>,
    redo: Vec<Project>,
}

/// The two validation points of a staged document edit.
#[derive(Debug)]
pub enum EditPhase<'a> {
    /// Prepare an individual command against the project at its position in the edit.
    Command(&'a mut Project, &'a mut Command),
    /// Validate the complete change before publishing it and advancing history.
    Commit {
        /// Current project, which still owns the undo boundary.
        before: &'a Project,
        /// Staged project to commit only if validation succeeds.
        after: &'a Project,
    },
}

impl Document {
    /// Wraps a project at revision zero.
    pub fn new(project: Project) -> Self {
        Self {
            next_note: project.next_note_number(),
            next_insert: project.next_id.insert,
            project,
            revision: 0,
            last_gesture: None,
            undo: VecDeque::new(),
            redo: Vec::new(),
            comparison: None,
        }
    }

    /// Borrows the current project for reading.
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Returns the number that will be assigned to the next added note, even after undo.
    pub fn next_note_number(&self) -> u64 {
        self.next_note
    }

    /// Returns the number of successful edit, undo and redo steps since opening.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Returns the number of steps available to undo and redo, respectively.
    pub fn history_depths(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    /// Bookmarks the current project and suspends its history until the comparison closes.
    pub fn begin_comparison(&mut self) {
        if self.comparison.is_none() {
            self.comparison = Some(Comparison {
                original: self.project.clone(),
                undo: mem::take(&mut self.undo),
                redo: mem::take(&mut self.redo),
            });
            self.last_gesture = None;
        }
    }

    /// Returns the immutable original of an open comparison.
    pub fn comparison_base(&self) -> Option<&Project> {
        self.comparison.as_ref().map(|ab| &ab.original)
    }

    /// Restores pre-comparison history, keeping B as one edit or restoring A.
    /// Returns true only if B was kept and differs from A.
    pub fn finish_comparison(&mut self, keep: bool) -> bool {
        let Some(ab) = self.comparison.take() else {
            return false;
        };
        self.undo = ab.undo;
        self.redo = ab.redo;
        self.last_gesture = None;
        let changed = self.project != ab.original;
        if keep && changed {
            self.push_undo(ab.original);
            self.redo.clear();
        } else if !keep {
            self.project = ab.original;
            self.revision += u64::from(changed);
        }
        keep && changed
    }

    /// Commits edits made in a live plugin editor as one new sound revision per target.
    ///
    /// # Errors
    /// Leaves the document untouched if preparation fails.
    pub fn edit_clap_states(
        &mut self,
        edits: impl IntoIterator<Item = (ClapTargetKey, ClapSound, Arc<[u8]>)>,
        prepare: impl FnOnce(&Project) -> Result<(), CommandError>,
    ) -> Result<bool, CommandError> {
        let mut staged = self.project.clone();
        let mut changed = false;
        for (key, source, bytes) in edits {
            if staged.clap_sound_for_key(&key).is_some_and(|sound| {
                sound.same_assignment(&source) && sound.state() != Some(&bytes)
            }) && let Some(id) = staged.clap_id_for_key(&key).map(str::to_owned)
            {
                changed |= staged.revise_clap_target(&id, bytes);
            }
        }
        if changed {
            prepare(&staged)?;
            self.commit_edit(staged, None);
        }
        Ok(changed)
    }

    /// Validates and applies one edit, incrementing the revision on success.
    ///
    /// ```
    /// use ff_core::{Command, Document, Project};
    ///
    /// let mut doc = Document::new(Project::new("song"));
    /// doc.execute(Command::TrackAdd { name: Some("lead".into()), patch: None, audio: false, position: None })?;
    /// assert_eq!(doc.project().tracks()[0].id(), "t1");
    /// assert_eq!(doc.revision(), 1);
    /// # Ok::<(), ff_core::CommandError>(())
    /// ```
    ///
    /// # Errors
    /// Returns a [`CommandError`] when the edit is invalid or an ID is unavailable.
    pub fn execute(&mut self, cmd: Command) -> Result<Outcome, CommandError> {
        self.execute_with(cmd, |_| Ok(()))
    }

    /// Applies an edit, sharing the previous undo step if it belongs to the same gesture.
    /// Each commit still increments the revision.
    ///
    /// # Errors
    /// Leaves the document untouched if the edit fails.
    pub fn execute_gesture(
        &mut self,
        cmd: Command,
        gesture: GestureId,
    ) -> Result<Outcome, CommandError> {
        self.execute_with_gesture(cmd, Some(gesture), |_| Ok(()))
    }

    /// Prepares and applies one edit in the same undo step.
    ///
    /// # Errors
    /// Leaves the document untouched if preparation or application fails.
    pub fn execute_with(
        &mut self,
        cmd: Command,
        prepare: impl FnMut(EditPhase<'_>) -> Result<(), CommandError>,
    ) -> Result<Outcome, CommandError> {
        self.execute_with_gesture(cmd, None, prepare)
    }

    /// Prepares and applies an edit with an optional gesture undo boundary.
    ///
    /// # Errors
    /// Leaves the document untouched if preparation or application fails.
    pub fn execute_with_gesture(
        &mut self,
        mut cmd: Command,
        gesture: Option<GestureId>,
        mut prepare: impl FnMut(EditPhase<'_>) -> Result<(), CommandError>,
    ) -> Result<Outcome, CommandError> {
        let command = cmd.spec().name;
        let mut staged = self.stage_edit();
        prepare(EditPhase::Command(&mut staged, &mut cmd))?;
        let Some(outcome) = staged.apply(cmd, LaneResponse::Include)? else {
            return Ok(Outcome::Changed { command });
        };
        if outcome.changes_project() {
            prepare(EditPhase::Commit {
                before: &self.project,
                after: &staged,
            })?;
            self.commit_edit(staged, gesture);
        }
        Ok(outcome)
    }

    /// Applies all commands as one undo step. An empty batch is a no-op.
    ///
    /// # Errors
    /// On failure, leaves the project and history untouched and reports the one-based command line.
    pub fn execute_batch(&mut self, cmds: Vec<Command>) -> Result<Outcome, CommandError> {
        self.execute_numbered_batch(
            cmds.into_iter()
                .enumerate()
                .map(|(index, cmd)| (index + 1, cmd)),
        )
    }

    /// Applies a batch that retains its original source line numbers.
    ///
    /// # Errors
    /// On failure, leaves the project and history untouched and reports the supplied line number.
    pub fn execute_numbered_batch(
        &mut self,
        cmds: impl IntoIterator<Item = (usize, Command)>,
    ) -> Result<Outcome, CommandError> {
        self.execute_numbered_batch_with(cmds, |_| Ok(()))
    }

    /// Prepares each batch command and validates the result before committing the batch.
    ///
    /// # Errors
    /// Leaves the project and history untouched on failure, reporting the line for
    /// command errors. Side effects of `prepare` outside the document are not rolled back.
    pub fn execute_numbered_batch_with(
        &mut self,
        cmds: impl IntoIterator<Item = (usize, Command)>,
        prepare: impl FnMut(EditPhase<'_>) -> Result<(), CommandError>,
    ) -> Result<Outcome, CommandError> {
        self.execute_numbered_batch_with_gesture(cmds, None, prepare)
    }

    /// Prepares and commits a batch with an optional gesture undo boundary.
    ///
    /// # Errors
    /// Leaves the project and history untouched on failure, reporting the line for
    /// command errors. Side effects of `prepare` outside the document are not rolled back.
    pub fn execute_numbered_batch_with_gesture(
        &mut self,
        cmds: impl IntoIterator<Item = (usize, Command)>,
        gesture: Option<GestureId>,
        mut prepare: impl FnMut(EditPhase<'_>) -> Result<(), CommandError>,
    ) -> Result<Outcome, CommandError> {
        let mut staged = self.stage_edit();
        let mut applied = 0;
        let mut changed = false;
        for (line, mut cmd) in cmds {
            let name = cmd.spec().name;
            let outcome = prepare(EditPhase::Command(&mut staged, &mut cmd))
                .and_then(|()| staged.apply(cmd, LaneResponse::Skip))
                .map_err(|error| error.at_line(line, name))?;
            changed |= outcome.as_ref().is_some_and(Outcome::changes_project);
            applied += 1;
        }
        if changed {
            prepare(EditPhase::Commit {
                before: &self.project,
                after: &staged,
            })?;
            self.commit_edit(staged, gesture);
        }
        Ok(Outcome::Batch { applied })
    }

    /// Preserves the last captured sound wherever this CLAP revision appears in history.
    pub fn capture_clap_state(&mut self, source: &Track, bytes: &Arc<[u8]>) {
        if let Some(sound) = source.clap_sound() {
            self.capture_clap_target(&ClapTargetKey::Instrument(source.key()), sound, bytes);
        }
    }

    /// Preserves captured instrument or insert bytes wherever this revision appears.
    pub fn capture_clap_target(
        &mut self,
        key: &ClapTargetKey,
        source: &ClapSound,
        bytes: &Arc<[u8]>,
    ) {
        self.project.capture_clap_target(key, source, bytes);
        for project in self.undo.iter_mut().chain(&mut self.redo) {
            project.capture_clap_target(key, source, bytes);
        }
    }

    /// Previews the target of an undo or redo without changing history.
    pub fn history_target(&self, redo: bool) -> Option<&Project> {
        if redo {
            self.redo.last()
        } else {
            self.undo.back()
        }
    }

    /// Restores the state before the last edit or batch.
    ///
    /// # Errors
    /// Returns `nothing_to_undo` if there is no prior edit.
    pub fn undo(&mut self) -> Result<Outcome, CommandError> {
        let previous = self.undo.pop_back().ok_or_else(|| {
            CommandError::new("nothing_to_undo", "nothing to undo.", "Make an edit first.")
        })?;
        self.redo.push(mem::replace(&mut self.project, previous));
        self.last_gesture = None;
        self.revision += 1;
        Ok(Outcome::Changed { command: "undo" })
    }

    /// Restores the most recently undone edit or batch.
    ///
    /// # Errors
    /// Returns `nothing_to_redo` if there is no undone edit to restore.
    pub fn redo(&mut self) -> Result<Outcome, CommandError> {
        let next = self.redo.pop().ok_or_else(|| {
            CommandError::new("nothing_to_redo", "nothing to redo.", "Undo an edit first.")
        })?;
        self.undo.push_back(mem::replace(&mut self.project, next));
        self.last_gesture = None;
        self.revision += 1;
        Ok(Outcome::Changed { command: "redo" })
    }

    fn stage_edit(&self) -> Project {
        let mut staged = self.project.clone();
        staged.next_id.note = self.next_note;
        staged.next_id.insert = self.next_insert;
        staged
    }

    fn commit_edit(&mut self, staged: Project, gesture: Option<GestureId>) {
        self.next_note = staged.next_note_number();
        self.next_insert = staged.next_id.insert;
        let before = mem::replace(&mut self.project, staged);
        if gesture.is_none() || self.last_gesture != gesture {
            self.push_undo(before);
        }
        self.last_gesture = gesture;
        self.redo.clear();
        self.revision += 1;
    }

    fn push_undo(&mut self, project: Project) {
        if self.undo.len() == 500 {
            self.undo.pop_front();
        }
        self.undo.push_back(project);
    }
}

impl Project {
    /// Starts a song with an empty MIDI track and an empty audio track, in that order.
    ///
    /// # Panics
    /// Panics if the built-in default preset is missing or a fresh project cannot allocate two IDs.
    pub fn with_starter_tracks(name: impl Into<String>) -> Self {
        let mut project = Self::new(name);
        for (name, kind) in [("MIDI", TrackKind::Notes), ("Audio", TrackKind::Audio)] {
            project
                .add_track(Some(name.into()), kind, None, None)
                .expect("a new project has the factory sounds and unused track IDs");
        }
        project
    }

    fn add_track(
        &mut self,
        name: Option<String>,
        kind: TrackKind,
        patch: Option<String>,
        position: Option<usize>,
    ) -> Result<String, CommandError> {
        let last = self.tracks.len() + 1;
        let index = track_slot(position.unwrap_or(last), last)?;
        let patch = patch.unwrap_or_else(|| self.default_track_patch(kind));
        self.resolve_sound(&patch)?;
        let track = empty_track(index, name, kind, patch);
        Ok(self.insert_track(index, track))
    }

    fn insert_track(&mut self, index: usize, track: Track) -> String {
        self.tracks.insert(index, Arc::new(track));
        self.renumber_tracks();
        self.tracks[index].id.clone()
    }

    fn renumber_tracks(&mut self) {
        // Read every old ID before writing any new ID. An old ID can already belong
        // to a different track in the new order, including after a removal.
        let ids: BTreeMap<_, _> = self
            .tracks
            .iter()
            .enumerate()
            .map(|(index, track)| (track.id.clone(), positional_track_id(index)))
            .collect();
        for track in &mut self.tracks {
            let id = &ids[track.id()];
            if track.id() != id {
                Arc::make_mut(track).id.clone_from(id);
            }
            super::inserts::remap_detectors(track, &ids);
        }
        self.next_id.track = self.tracks.len() as u64 + 1;
    }

    fn apply_tune(
        &mut self,
        target: &str,
        pad: Option<Pitch>,
        setting: &TuneSetting,
    ) -> Result<(), CommandError> {
        match setting {
            TuneSetting::Clip { pitch_cents } => {
                self.clip_mut(target)?.audio_mut()?.set_pitch(*pitch_cents)
            }
            TuneSetting::Pad { kit, pad_pitch } => {
                let note = pad.expect("pad tuning is prepared with an explicit receive note");
                let patch = self
                    .resolve_kit(kit)?
                    .0
                    .pad(&note.midi().to_string())?
                    .patch
                    .clone();
                self.set_pad(kit, note, patch, Some(*pad_pitch), None)
            }
            TuneSetting::Sampler {
                patch,
                block,
                sampler_key,
            } => {
                self.check_sampler(patch, block)?;
                self.patch_mut(patch)?
                    .set_param(&format!("{block}.key"), &serde_json::json!(sampler_key))
            }
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one exhaustive dispatch keeps all edits accounted for"
    )]
    fn apply(
        &mut self,
        cmd: Command,
        lane_response: LaneResponse,
    ) -> Result<Option<Outcome>, CommandError> {
        cmd.validate()?;
        let command = cmd.spec().name;
        let changed = Outcome::Changed { command };
        let automation_outcome = |track, lane: Option<&Lane>| match lane_response {
            LaneResponse::Include => Outcome::Automation {
                track,
                lane: lane.cloned(),
            },
            LaneResponse::Skip => Outcome::Changed { command },
        };
        let outcome = match cmd {
            Command::TrackAdd {
                name,
                patch,
                audio,
                position,
            } => {
                let kind = if audio {
                    TrackKind::Audio
                } else {
                    TrackKind::Notes
                };
                let track = self.add_track(name, kind, patch, position)?;
                Outcome::Track { track }
            }
            Command::AutomationSet {
                track,
                target,
                beat,
                value,
                param,
            } => {
                let param = param.filter(|_| split_param_target(&target).is_some());
                let value = self
                    .require_automation_target(&track, &target, param.as_ref())?
                    .point_value(&target, value)?;
                let mut lanes = self.lanes_mut(&track)?;
                let lane = lanes.set_point(target, beat, value, param);
                automation_outcome(track.clone(), Some(lane))
            }
            Command::AutomationRemove {
                track,
                target,
                beat,
            } => {
                let mut lanes = self.lanes_mut(&track)?;
                let lane = lanes.remove_point(&target, beat)?;
                automation_outcome(track.clone(), lane)
            }
            Command::AutomationClear {
                track,
                target,
                from,
                to,
            } => {
                let mut lanes = self.lanes_mut(&track)?;
                let lane = lanes.clear_points(&target, from, to)?;
                automation_outcome(track.clone(), lane)
            }
            Command::AutomationMove {
                track,
                target,
                beat,
                to,
                value,
            } => {
                let resolved = self.require_automation_target(&track, &target, None)?;
                let mut lanes = self.lanes_mut(&track)?;
                let lane = lanes.move_point(&target, beat, to, value, resolved)?;
                automation_outcome(track.clone(), Some(lane))
            }
            Command::AutomationEnable { track, target, on } => {
                let mut lanes = self.lanes_mut(&track)?;
                let lane = lanes.enable_lane(&target, on)?;
                automation_outcome(track.clone(), Some(lane))
            }
            Command::ClipAdd {
                track,
                start,
                length,
            } => {
                let index = self.track_index_of_kind(&track, TrackKind::Notes)?;
                let clip = self.insert_clip(index, start, length, None)?;
                Outcome::Clip { clip }
            }
            Command::AudioImport {
                file,
                track,
                start,
                length,
                seconds,
                source_stem,
            } => {
                let (Some(seconds), Some(length)) = (seconds, length) else {
                    return Err(CommandError::new(
                        "invalid_command",
                        "audio import was not prepared.",
                        "Run fast-forward audio import with the path of an audio file.",
                    ));
                };
                let audio = AudioClip::imported(file, seconds, self.tempo)?;
                self.import_audio(
                    track,
                    source_stem,
                    start.unwrap_or(Ticks::ZERO),
                    length,
                    audio,
                )?
            }
            Command::AudioOffset { clip, seconds } => {
                self.clip_mut(&clip)?.audio_mut()?.set_offset(seconds)?;
                changed
            }
            Command::AudioGain { clip, db } => {
                self.clip_mut(&clip)?.audio_mut()?.set_gain(db);
                changed
            }
            Command::AudioSourceTempo { clip, bpm } => {
                self.clip_mut(&clip)?.audio_mut()?.set_source_tempo(bpm);
                changed
            }
            Command::AudioSwing { clip, grid, amount } => {
                self.clip_mut(&clip)?.audio_mut()?.set_swing(grid, amount);
                changed
            }
            Command::AudioPitch {
                clip,
                semitones,
                cents,
            } => {
                self.clip_mut(&clip)?
                    .audio_mut()?
                    .set_pitch(semitones * 100 + cents)?;
                changed
            }
            Command::AudioFade {
                clip,
                fade_in,
                fade_out,
                curve,
            } => {
                self.clip_mut(&clip)?.set_fade(fade_in, fade_out, curve)?;
                changed
            }
            Command::AudioCrossfade { clip, beats } => {
                self.clip_mut(&clip)?.set_crossfade(beats)?;
                changed
            }
            Command::ClipMute { clip, on } => {
                let clip = self.clip_mut(&clip)?;
                clip.muted = on.unwrap_or(!clip.muted);
                changed
            }
            Command::ClipSplit { clip, beat } => self.split_clip(&clip, beat)?,
            Command::ClipRemove { clip } => {
                self.remove_clips(&clip)?;
                changed
            }
            Command::ClipMove { clip, start, track } => {
                self.move_clip(&clip, start, track.as_deref())?;
                changed
            }
            Command::ClipCopy {
                clip,
                start,
                track,
                snapshot,
            } => self.copy_clip(&clip, start, track.as_deref(), snapshot)?,
            Command::ClipLength { clip, length } => {
                self.resize_clip(&clip, length)?;
                changed
            }
            Command::ClipSpan { clip, span } => {
                self.set_clip_span(&clip, span)?;
                changed
            }
            Command::ClipLoop { clip, count } => {
                let span = self.clip(&clip)?.1.span_for_loops(count);
                self.set_clip_span(&clip, span)?;
                changed
            }
            Command::NoteAdd {
                track,
                pitch,
                start,
                length,
                vel,
            } => self.add_note(&track, pitch, start, length, vel)?,
            Command::TempoSet { bpm } => {
                self.tempo = bpm;
                Outcome::Tempo { tempo: bpm }
            }
            Command::ScaleSet { root, mode } => {
                self.scale = Some(Scale { root, mode });
                Outcome::Scale { scale: self.scale }
            }
            Command::ScaleClear => {
                self.require_scale()?;
                self.scale = None;
                Outcome::Scale { scale: None }
            }
            Command::ScaleMatch {
                clip,
                resolved: Some((detected, pitch_cents)),
            } => {
                let target = self.require_scale()?;
                let audio = self.clip_mut(&clip)?.audio_mut()?;
                let prior = audio.pitch_cents();
                audio.set_pitch(pitch_cents)?;
                Outcome::ScaleMatch {
                    clip,
                    detected,
                    target_root: target.root,
                    target_scale: target.to_string(),
                    delta_cents: pitch_cents - prior,
                    pitch_cents,
                    already_matched: pitch_cents == prior,
                }
            }
            Command::ScaleMatch { .. } => {
                return Err(CommandError::new(
                    "invalid_command",
                    "scale match requires an analysis of the clip's audio.",
                    "Run fast-forward scale match with an audio clip ID.",
                ));
            }
            Command::TuneSet {
                target,
                pad,
                resolved,
                ..
            } => {
                let tune = resolved.ok_or_else(|| {
                    CommandError::new(
                        "invalid_command",
                        "tune set requires a measured pitch.",
                        "Run fast-forward tune detect to measure the sound.",
                    )
                })?;
                let already_tuned = tune.delta_cents == 0;
                if !already_tuned {
                    self.apply_tune(&target, pad, &tune.setting)?;
                }
                Outcome::Tune {
                    target,
                    pad: pad.map(|note| pitch_name(note.midi())),
                    tune,
                    already_tuned,
                }
            }
            Command::ScaleFix { track, note, round } => {
                self.fix_scale(track, note.as_deref().unwrap_or_default(), round)?
            }
            Command::LoopSet { start, end } => {
                self.loop_region.start = start;
                self.loop_region.end = end;
                changed
            }
            Command::LoopOn | Command::LoopOff => {
                self.loop_region.enabled = matches!(cmd, Command::LoopOn);
                changed
            }
            Command::TrackMove { track, position } => {
                let from = self.track_index(&track)?;
                let to = track_slot(position, self.tracks.len())?;
                if from == to {
                    return Ok(None);
                }
                let track = self.tracks.remove(from);
                self.tracks.insert(to, track);
                self.renumber_tracks();
                changed
            }
            Command::TrackRemove { track } => {
                let index = self.track_index(&track)?;
                self.tracks.remove(index);
                self.renumber_tracks();
                changed
            }
            Command::InsertAdd {
                track,
                kind,
                plugin,
            } => {
                let insert = self.add_insert(&track, kind, plugin)?;
                Outcome::Insert { track, insert }
            }
            Command::InsertMove {
                track,
                insert,
                position,
            } => {
                self.track_mut(&track)?.move_insert(&insert, position)?;
                changed
            }
            Command::InsertRemove { track, insert } => {
                self.track_mut(&track)?.remove_insert(&insert)?;
                changed
            }
            Command::InsertBypass { track, insert, on } => {
                self.track_mut(&track)?.bypass_insert(&insert, on)?;
                changed
            }
            Command::InsertEq {
                track,
                insert,
                band,
                shape,
                frequency_hz,
                gain_db,
                q,
                slope_db,
            } => {
                self.track_mut(&track)?.edit_eq(&insert, band, |band| {
                    band.edit(shape, frequency_hz, gain_db, q, slope_db)
                })?;
                changed
            }
            Command::InsertCompressor {
                track,
                insert,
                threshold_db,
                ratio,
                attack_ms,
                release_ms,
                makeup_db,
                detector,
            } => {
                self.edit_compressor(&track, &insert, detector, |settings| {
                    settings.threshold_db = threshold_db.unwrap_or(settings.threshold_db);
                    settings.ratio = ratio.unwrap_or(settings.ratio);
                    settings.attack_ms = attack_ms.unwrap_or(settings.attack_ms);
                    settings.release_ms = release_ms.unwrap_or(settings.release_ms);
                    settings.makeup_db = makeup_db.unwrap_or(settings.makeup_db);
                })?;
                changed
            }
            Command::TrackRename { track, name } => {
                self.track_mut(&track)?.name = name;
                changed
            }
            Command::TrackVolume { track, db } => {
                self.track_mut(&track)?.volume_db = db;
                changed
            }
            Command::TrackPan { track, pan } => {
                self.track_mut(&track)?.pan = pan;
                changed
            }
            Command::TrackInput { track, channel } => {
                self.track_mut(&track)?.input_channel = channel;
                changed
            }
            Command::TrackMute { track, on } => {
                let track = self.track_mut(&track)?;
                track.muted = on.unwrap_or(!track.muted);
                changed
            }
            Command::TrackSolo { track, on } => {
                let track = self.track_mut(&track)?;
                track.soloed = on.unwrap_or(!track.soloed);
                changed
            }
            Command::MasterVolume { db } => {
                self.master.volume_db = db;
                changed
            }
            Command::MasterLimiter { on, gain_db } => {
                if let Some(db) = gain_db {
                    self.master.limiter_gain_db = db;
                }
                if let Some(on) = on {
                    self.master.limiter = on;
                } else if gain_db.is_none() {
                    self.master.limiter = !self.master.limiter;
                }
                changed
            }
            Command::MasterEffectAdd { kind, id, plugin } => {
                if let Some(plugin) = plugin {
                    Outcome::MasterEffect {
                        effect: self.add_clap_bus_effect(None, plugin)?,
                    }
                } else {
                    self.master.effects.add_effect(&kind, id)?;
                    changed
                }
            }
            Command::MasterEffectBypass { effect, on } => {
                self.master.effects.bypass_effect(&effect, on)?;
                changed
            }
            Command::MasterEffectMove { effect, position } => {
                self.master.effects.move_effect(&effect, position)?;
                changed
            }
            Command::MasterEffectRemove { block } => {
                self.master.effects.remove_effect(&block)?;
                changed
            }
            Command::MasterEffectSet { parameter, value } => {
                self.master.effects.set_effect(&parameter, &value)?;
                changed
            }
            Command::ReturnAdd { name, effect } => Outcome::Return {
                ret: self.add_return(name, effect.as_deref())?,
            },
            Command::ReturnRemove { ret } => {
                self.remove_return(&ret)?;
                changed
            }
            Command::ReturnVolume { ret, db } => {
                self.return_mut(&ret)?.volume_db = db;
                changed
            }
            Command::ReturnPan { ret, pan } => {
                self.return_mut(&ret)?.pan = pan;
                changed
            }
            Command::ReturnMute { ret, on } => {
                let ret = self.return_mut(&ret)?;
                ret.muted = on.unwrap_or(!ret.muted);
                changed
            }
            Command::ReturnEffectAdd {
                ret,
                kind,
                id,
                plugin,
            } => {
                if let Some(plugin) = plugin {
                    let effect = self.add_clap_bus_effect(Some(&ret), plugin)?;
                    Outcome::ReturnEffect { ret, effect }
                } else {
                    self.return_mut(&ret)?.effects.add_effect(&kind, id)?;
                    changed
                }
            }
            Command::ReturnEffectBypass { ret, effect, on } => {
                self.return_mut(&ret)?.effects.bypass_effect(&effect, on)?;
                changed
            }
            Command::ReturnEffectMove {
                ret,
                effect,
                position,
            } => {
                self.return_mut(&ret)?
                    .effects
                    .move_effect(&effect, position)?;
                changed
            }
            Command::ReturnEffectRemove { ret, block } => {
                self.return_mut(&ret)?.effects.remove_effect(&block)?;
                changed
            }
            Command::ReturnEffectSet {
                ret,
                parameter,
                value,
            } => {
                self.return_mut(&ret)?
                    .effects
                    .set_effect(&parameter, &value)?;
                changed
            }
            Command::SendSet { track, ret, db } => {
                self.set_send(&track, ret, db)?;
                changed
            }
            Command::SendRemove { track, ret } => {
                self.remove_send(&track, &ret)?;
                changed
            }
            Command::NoteSet {
                note,
                pitch,
                start,
                length,
                vel,
            } => {
                self.set_note(&note, pitch, start, length, vel)?;
                changed
            }
            Command::NoteQuantize { note, grid, amount } => {
                let (numerator, denominator) = percent_ratio(amount);
                self.move_note_starts(&note, "quantizing", |start, range| {
                    let target = nearest_grid(grid, start, range).unwrap_or(start);
                    start.plus(target.minus(start).scale(numerator, denominator))
                })?;
                changed
            }
            Command::NoteSwing { note, grid, amount } => {
                let delay = swing_delay(grid, amount);
                self.move_note_starts(&note, "swinging", |start, range| {
                    nearest_swing(grid, start, range, delay).unwrap_or(start)
                })?;
                changed
            }
            Command::NoteCopy { note, to, clip } => self.copy_notes(&note, to, clip.as_deref())?,
            Command::NoteRemove { note } => {
                self.remove_notes(&note)?;
                changed
            }
            Command::NoteClear { track, from, to } => {
                let index = self.track_index_of_kind(&track, TrackKind::Notes)?;
                for clip in &mut Arc::make_mut(&mut self.tracks[index]).clips {
                    clip.notes.retain(|note| !note.starts_in(from, to));
                }
                changed
            }
            Command::TrackPatch { track, patch } => {
                let index = self.track_index_of_kind(&track, TrackKind::Notes)?;
                let entry = self.resolve_sound(&patch)?;
                let current = self.tracks[index].patch();
                // An explicit factory reference is a storage choice even if the sound is unchanged.
                if current == Some(patch.as_str())
                    || (patch == entry.id.name
                        && self
                            .track_sound(&self.tracks[index])
                            .is_some_and(|old| old.id == entry.id))
                {
                    return Ok(None);
                }
                Arc::make_mut(&mut self.tracks[index]).patch = TrackSound::Native(patch);
                changed
            }
            Command::TrackPlugin { track, plugin } => {
                let index = self.track_index_of_kind(&track, TrackKind::Notes)?;
                if self.tracks[index].clap_id() == Some(plugin.as_str()) {
                    return Ok(None);
                }
                Arc::make_mut(&mut self.tracks[index]).patch =
                    TrackSound::Clap(ClapSound::new(plugin));
                changed
            }
            Command::PluginParamSet { target, state, .. }
            | Command::PluginPresetLoad { target, state, .. } => {
                let preset = command == "plugin preset load";
                let Some(prepared) = state.filter(|prepared| {
                    self.revise_clap_target(&target, Arc::clone(&prepared.bytes))
                }) else {
                    let (code, message) = if preset {
                        (
                            "preset_unprepared",
                            "The CLAP preset load has no prepared state for this target.",
                        )
                    } else {
                        (
                            "param_unprepared",
                            "The CLAP parameter edit has no prepared state for this target.",
                        )
                    };
                    return Err(CommandError::new(
                        code,
                        message,
                        "Prepare the edit with the CLAP host before applying it.",
                    ));
                };
                Outcome::ClapEdit(prepared.reply)
            }
            Command::PatchNew { name, from } => {
                self.add_patch(name, from.as_deref())?;
                changed
            }
            Command::PatchImport { file, r#as } => {
                self.import_patch(Path::new(&file), r#as)?;
                changed
            }
            Command::PatchRemove { name } => {
                self.remove_patch(&name)?;
                changed
            }
            Command::PatchRename { name, new } => {
                self.rename_patch(&name, new)?;
                changed
            }
            Command::KitNew { name, from } => {
                self.add_kit(name, from.as_deref())?;
                changed
            }
            Command::KitImport { file, r#as } => {
                self.import_kit(Path::new(&file), r#as)?;
                changed
            }
            Command::KitRename { kit, name } => {
                self.rename_kit(&kit, name)?;
                changed
            }
            Command::KitRemove { kit } => {
                self.remove_kit(&kit)?;
                changed
            }
            Command::KitPadSet {
                kit,
                note,
                patch,
                pitch,
                label,
            } => {
                self.set_pad(&kit, note, patch, pitch, label)?;
                changed
            }
            Command::KitPadRemove { kit, note } => {
                self.remove_pad(&kit, note)?;
                changed
            }
            Command::BlockAdd { patch, kind, id } => {
                self.patch_mut(&patch)?.add_block(parse_kind(&kind)?, id)?;
                changed
            }
            Command::BlockRemove { patch, block } => {
                self.patch_mut(&patch)?.remove_block(&block)?;
                changed
            }
            Command::BlockSet {
                patch,
                parameter,
                value,
            } => {
                self.patch_mut(&patch)?.set_param(&parameter, &value)?;
                changed
            }
            Command::SampleSet { patch, block, file } => {
                self.check_sampler(&patch, &block)?;
                self.patch_mut(&patch)?
                    .set_param(&format!("{block}.sample"), &serde_json::json!(file))?;
                Outcome::SampleSet {
                    patch,
                    block,
                    sample: file,
                }
            }
            Command::CableAdd {
                patch,
                from,
                to,
                amount,
            } => {
                self.patch_mut(&patch)?.add_cable(from, to, amount)?;
                changed
            }
            Command::CableRemove { patch, from, to } => {
                self.patch_mut(&patch)?.remove_cable(&from, &to)?;
                changed
            }
            Command::TrackList
            | Command::InsertList { .. }
            | Command::Blocks
            | Command::AudioInfo { .. }
            | Command::AudioMeasure { .. }
            | Command::AudioTempo { .. }
            | Command::AudioScale { .. }
            | Command::AudioFundamental { .. }
            | Command::AudioCompare { .. }
            | Command::AudioBuffer { .. }
            | Command::AudioList
            | Command::PatchList { .. }
            | Command::PatchShow { .. }
            | Command::PluginList { .. }
            | Command::PluginPresetList { .. }
            | Command::PluginPresetFolderSet { .. }
            | Command::PluginPresetFolderRemove { .. }
            | Command::PluginPresetFolderList
            | Command::PluginParamList { .. }
            | Command::PluginParamGet { .. }
            | Command::PluginInfo { .. }
            | Command::PluginShow { .. }
            | Command::KitList
            | Command::KitShow { .. }
            | Command::PatchExport { .. }
            | Command::KitExport { .. }
            | Command::PatchAudition { .. }
            | Command::KitAudition { .. }
            | Command::NoteList { .. }
            | Command::ScaleCheck { .. }
            | Command::ScaleDetect { .. }
            | Command::TuneDetect { .. }
            | Command::ScaleReport
            | Command::ClipList { .. }
            | Command::State
            | Command::Mixer
            | Command::AutomationList { .. }
            | Command::AutomationTargets { .. }
            | Command::Meters
            | Command::Commands
            | Command::Skill { .. }
            | Command::SkillInstall
            | Command::ProjectNew { .. }
            | Command::Render { .. }
            | Command::Listen { .. }
            | Command::Measure { .. }
            | Command::Spectrum { .. }
            | Command::Clash { .. }
            | Command::Overview { .. }
            | Command::Undo
            | Command::Redo
            | Command::AbStart { .. }
            | Command::AbSwitch { .. }
            | Command::AbMatch { .. }
            | Command::AbKeep
            | Command::AbDiscard
            | Command::AbStatus
            | Command::Save { .. }
            | Command::Open { .. }
            | Command::Quit { .. }
            | Command::Status
            | Command::Play
            | Command::Record
            | Command::ClickOn
            | Command::ClickOff
            | Command::CountInOn
            | Command::CountInOff
            | Command::MidiList
            | Command::MidiConnect { .. }
            | Command::MidiRescan
            | Command::InputList
            | Command::InputSelect { .. }
            | Command::InputOff
            | Command::InputStatus
            | Command::HumEnable
            | Command::HumDisable
            | Command::HumStatus
            | Command::CueEnable { .. }
            | Command::CueDisable
            | Command::CueList
            | Command::TrackArm { .. }
            | Command::Stop
            | Command::Seek { .. }
            | Command::Serve { .. }
            | Command::Generate { .. }
            | Command::GenerateModels
            | Command::GenerateModelsDir { .. }
            | Command::ImportAbleton { .. }
            | Command::LauncherInstall
            | Command::LauncherRemove
            | Command::ControllerSetup { .. }
            | Command::ControllerStatus
            | Command::Batch => {
                return Err(CommandError::new(
                    "not_an_edit",
                    format!("{} is not an individual project edit.", cmd.spec().name),
                    "Pass individual edit commands to the document or batch.",
                ));
            }
        };
        Ok(Some(outcome))
    }

    fn import_audio(
        &mut self,
        track: Option<String>,
        source_stem: Option<String>,
        start: Ticks,
        length: Ticks,
        audio: AudioClip,
    ) -> Result<Outcome, CommandError> {
        let file = audio.file().to_owned();
        let seconds = audio.seconds();
        let (track, clip) = if let Some(track) = track {
            let index = self.track_index_of_kind(&track, TrackKind::Audio)?;
            let clip = self.insert_clip(index, start, length, Some(audio))?;
            (track, clip)
        } else {
            let clip = next_id(&mut self.next_id.clip, 'c')?;
            let index = self.tracks.len();
            let mut added = empty_track(
                index,
                source_stem,
                TrackKind::Audio,
                self.default_track_patch(TrackKind::Audio),
            );
            added
                .clips
                .push(Clip::empty(clip.clone(), start, length, Some(audio)));
            (self.insert_track(index, added), clip)
        };
        Ok(Outcome::AudioImport {
            track,
            clip,
            file,
            seconds,
        })
    }

    fn clip_mut(&mut self, id: &str) -> Result<&mut Clip, CommandError> {
        let (track, clip) = self.clip_index(id)?;
        Ok(&mut Arc::make_mut(&mut self.tracks[track]).clips[clip])
    }

    fn insert_clip(
        &mut self,
        index: usize,
        start: Ticks,
        length: Ticks,
        audio: Option<AudioClip>,
    ) -> Result<String, CommandError> {
        let (clip, slot, next_clip) = self.clip_insertion_slot(index, start, length)?;
        Arc::make_mut(&mut self.tracks[index])
            .clips
            .insert(slot, Clip::empty(clip.clone(), start, length, audio));
        self.next_id.clip = next_clip;
        Ok(clip)
    }

    fn clip_insertion_slot(
        &self,
        index: usize,
        start: Ticks,
        length: Ticks,
    ) -> Result<(String, usize, u64), CommandError> {
        let mut next_clip = self.next_id.clip;
        let clip = next_id(&mut next_clip, 'c')?;
        let slot = self.tracks[index].clip_slot(
            format_args!("clip {clip}"),
            start,
            start.plus(length),
            None,
        )?;
        Ok((clip, slot, next_clip))
    }

    fn move_clip(
        &mut self,
        id: &str,
        start: Ticks,
        track: Option<&str>,
    ) -> Result<(), CommandError> {
        let (source, index) = self.clip_index(id)?;
        let target = self.clip_target(source, track)?;
        let clip = &self.tracks[source].clips[index];
        let delta = clip.move_delta(start)?;
        let skip = (source == target).then_some(index);
        let slot = self.tracks[target].clip_slot(
            format_args!("clip {id}"),
            start,
            start.plus(clip.span()),
            skip,
        )?;
        let mut clip = Arc::make_mut(&mut self.tracks[source]).clips.remove(index);
        clip.shift_by(delta);
        Arc::make_mut(&mut self.tracks[target])
            .clips
            .insert(slot, clip);
        Ok(())
    }

    fn split_clip(&mut self, id: &str, beat: Ticks) -> Result<Outcome, CommandError> {
        let (track, index) = self.clip_index(id)?;
        let clip = &self.tracks[track].clips[index];
        if beat <= clip.start() || beat >= clip.end() {
            return Err(CommandError::new(
                "invalid_split",
                format!("beat {} is not inside clip {id}.", beat.beats()),
                "Choose a beat strictly between the clip start and end.",
            ));
        }
        let mut ids = self.next_id.clone();
        let right_id = next_id(&mut ids.clip, 'c')?;
        let mut left = Clip::empty(id.to_owned(), clip.start(), beat.minus(clip.start()), None);
        let mut right = Clip::empty(right_id.clone(), beat, clip.end().minus(beat), None);
        left.muted = clip.muted;
        right.muted = clip.muted;
        if clip.audio().is_some() {
            clip.split_audio(&mut left, &mut right, self.tempo());
        } else {
            Self::split_notes(clip, beat, &mut left, &mut right, &mut ids.note)?;
        }
        Arc::make_mut(&mut self.tracks[track])
            .clips
            .splice(index..=index, [left, right]);
        self.next_id = ids;
        Ok(Outcome::ClipSplit {
            left: id.to_owned(),
            right: right_id,
        })
    }

    fn split_notes(
        clip: &Clip,
        beat: Ticks,
        left: &mut Clip,
        right: &mut Clip,
        next_note: &mut u64,
    ) -> Result<(), CommandError> {
        let out_of_range = || {
            CommandError::new(
                "invalid_split",
                format!(
                    "splitting clip {} would put notes or clip lengths outside the supported beat range.",
                    clip.id()
                ),
                "Reduce the arrangement span with fast-forward clip span first.",
            )
        };
        // Materialize each pass, since only the pass at the cut has different notes.
        if [left.length, right.length]
            .into_iter()
            .any(|length| length > Ticks::INPUT_LIMIT.times(2).plus(Ticks::BAR))
        {
            return Err(out_of_range());
        }
        for pass in 0..clip.loops() {
            for note in &clip.notes {
                let Some(sounding) = clip.sounding(note, pass) else {
                    break;
                };
                let mut segment = note.clone();
                segment.start = sounding.start;
                if segment.start > Ticks::INPUT_LIMIT {
                    return Err(out_of_range());
                }
                if pass != 0 {
                    segment.id = next_id(next_note, 'n')?;
                }
                if sounding.start < beat {
                    segment.length = sounding.end.min(beat).minus(sounding.start);
                    left.notes.push(segment.clone());
                    if sounding.end <= beat {
                        continue;
                    }
                    segment.start = beat;
                    segment.id = next_id(next_note, 'n')?;
                }
                segment.length = sounding.end.minus(segment.start);
                right.notes.push(segment);
            }
        }
        left.notes.sort_unstable_by(Note::order);
        right.notes.sort_unstable_by(Note::order);
        Ok(())
    }

    fn copy_clip(
        &mut self,
        id: &str,
        start: Ticks,
        track: Option<&str>,
        snapshot: Option<Box<Clip>>,
    ) -> Result<Outcome, CommandError> {
        let (target, mut copy) = if let Some(snapshot) = snapshot {
            // A clipboard snapshot can outlive the source clip and track.
            let track = track.ok_or_else(|| {
                CommandError::new(
                    "missing_parameter",
                    "a clipboard copy needs a destination track.",
                    "Select a track to paste onto.",
                )
            })?;
            let kind = if snapshot.audio().is_some() {
                TrackKind::Audio
            } else {
                TrackKind::Notes
            };
            (self.track_index_of_kind(track, kind)?, *snapshot)
        } else {
            let (source, index) = self.clip_index(id)?;
            let target = self.clip_target(source, track)?;
            (target, self.tracks[source].clips[index].clone())
        };
        let delta = copy.move_delta(start)?;
        let slot = self.tracks[target].clip_slot(
            format_args!("copy of {id}"),
            start,
            start.plus(copy.span()),
            None,
        )?;
        let mut ids = self.next_id.clone();
        let id = next_id(&mut ids.clip, 'c')?;
        copy.id.clone_from(&id);
        copy.shift_by(delta);
        for note in &mut copy.notes {
            note.id = next_id(&mut ids.note, 'n')?;
        }
        // New IDs can change the lexical order of notes with the same start and pitch.
        copy.notes.sort_unstable_by(Note::order);
        Arc::make_mut(&mut self.tracks[target])
            .clips
            .insert(slot, copy);
        self.next_id = ids;
        Ok(Outcome::Clip { clip: id })
    }

    fn clip_target(&self, source: usize, track: Option<&str>) -> Result<usize, CommandError> {
        track.map_or(Ok(source), |id| {
            self.track_index_of_kind(id, self.tracks[source].kind)
        })
    }

    fn resize_clip(&mut self, id: &str, length: Ticks) -> Result<(), CommandError> {
        let (track, index) = self.clip_index(id)?;
        let track = &mut self.tracks[track];
        let clip = &track.clips[index];
        let end = clip.start.plus(length);
        track.clip_slot(
            format_args!("clip {id}"),
            clip.start,
            clip.start.plus(clip.span_with_length(length)),
            Some(index),
        )?;
        if let Some(note) = clip.notes.last().filter(|note| note.start >= end) {
            let end = end.beats();
            return Err(CommandError::new(
                "clip_too_short",
                format!(
                    "clip {id} cannot end at beat {end}: note {} starts at beat {}.",
                    note.id,
                    note.start.beats()
                ),
                format!(
                    "Move or remove the notes from beat {end} on first, e.g. fast-forward note clear {} --from {end}.",
                    track.id
                ),
            ));
        }
        Arc::make_mut(track).clips[index].set_window_end(end);
        Ok(())
    }

    fn set_clip_span(&mut self, id: &str, span: Ticks) -> Result<(), CommandError> {
        let (track, index) = self.clip_index(id)?;
        let track = &mut self.tracks[track];
        let clip = &track.clips[index];
        if span > clip.span_for_loops(*CLIP_LOOPS.end()) {
            return Err(CommandError::new(
                "invalid_span",
                format!("clip {id} cannot exceed {} passes.", CLIP_LOOPS.end()),
                "Use a shorter clip span or a longer pass length.",
            ));
        }
        track.clip_slot(
            format_args!("clip {id}"),
            clip.start,
            clip.start.plus(span),
            Some(index),
        )?;
        Arc::make_mut(track).clips[index].span = span;
        Ok(())
    }

    fn remove_clips(&mut self, ids: &[String]) -> Result<(), CommandError> {
        let mut remove = BTreeSet::new();
        for id in ids {
            self.clip(id)?;
            if !remove.insert(id) {
                return Err(CommandError::new(
                    "duplicate_clip",
                    format!("duplicate clip ID {id:?}."),
                    "Pass each clip ID once.",
                ));
            }
        }
        for track in &mut self.tracks {
            if track.clips.iter().any(|clip| remove.contains(&clip.id)) {
                Arc::make_mut(track)
                    .clips
                    .retain(|clip| !remove.contains(&clip.id));
            }
        }
        Ok(())
    }

    fn add_note(
        &mut self,
        id: &str,
        pitch: Pitch,
        start: Ticks,
        length: Ticks,
        vel: u8,
    ) -> Result<Outcome, CommandError> {
        let index = self.track_index_of_kind(id, TrackKind::Notes)?;
        let mut next_note = self.next_id.note;
        let note = next_id(&mut next_note, 'n')?;
        let mut event = Note {
            id: note.clone(),
            pitch,
            start,
            length,
            vel,
        };
        let note_end = start.plus(length);
        let track = &mut self.tracks[index];
        match track.placement(start) {
            Ok(index) => {
                let clips = &mut Arc::make_mut(track).clips;
                let next_start = clips.get(index + 1).map(Clip::start);
                let clip = &mut clips[index];
                if clip.span == clip.length {
                    clip.set_window_end(clip.end_to_fit(note_end, next_start));
                } else {
                    event.start = clip
                        .start
                        .plus(start.minus(clip.start).remainder(clip.length));
                }
                let slot = clip
                    .notes
                    .partition_point(|existing| existing.order(&event).is_lt());
                clip.notes.insert(slot, event);
            }
            Err(index) => {
                let id = next_id(&mut self.next_id.clip, 'c')?;
                let clips = &mut Arc::make_mut(track).clips;
                let end = bar_end(note_end, clips.get(index).map(Clip::start));
                let bar = start.bar_floor();
                let start = index
                    .checked_sub(1)
                    .map_or(bar, |prev| clips[prev].end().max(bar));
                clips.insert(
                    index,
                    Clip {
                        id,
                        start,
                        length: end.minus(start),
                        span: end.minus(start),
                        muted: false,
                        audio: None,
                        notes: vec![event],
                    },
                );
            }
        }
        self.next_id.note = next_note;
        Ok(Outcome::Note { note })
    }

    fn set_note(
        &mut self,
        note: &str,
        pitch: Option<Pitch>,
        start: Option<Ticks>,
        length: Option<Ticks>,
        vel: Option<u8>,
    ) -> Result<(), CommandError> {
        let (track, clip, index) = self.note_index(note)?;
        let track = &mut self.tracks[track];
        let current = &track.clips[clip];
        let event = &current.notes[index];
        let start = start.unwrap_or(event.start);
        let length = length.unwrap_or(event.length);
        let end = current.end_to_fit(
            start.plus(length),
            track.clips.get(clip + 1).map(Clip::start),
        );
        if start < current.start || start >= end {
            return Err(CommandError::new(
                "outside_clip",
                format!(
                    "note {note} cannot start at beat {}: its clip {} covers beats {} to {}.",
                    start.beats(),
                    current.id,
                    current.start.beats(),
                    current.window_end().beats()
                ),
                "Keep the start inside the clip.",
            ));
        }
        let clip = &mut Arc::make_mut(track).clips[clip];
        clip.set_window_end(end);
        let event = &mut clip.notes[index];
        event.start = start;
        event.length = length;
        event.vel = vel.unwrap_or(event.vel);
        clip.set_note_pitches(pitch.map(|pitch| (index, pitch)));
        Ok(())
    }

    pub(super) fn track_mut(&mut self, id: &str) -> Result<&mut Track, CommandError> {
        let index = self.track_index(id)?;
        Ok(Arc::make_mut(&mut self.tracks[index]))
    }

    fn note_index(&self, id: &str) -> Result<(usize, usize, usize), CommandError> {
        self.tracks
            .iter()
            .enumerate()
            .find_map(|(track, t)| {
                t.clips.iter().enumerate().find_map(|(clip, c)| {
                    c.notes
                        .iter()
                        .position(|n| n.id == id)
                        .map(|index| (track, clip, index))
                })
            })
            .ok_or_else(|| {
                CommandError::new(
                    "unknown_note",
                    format!("note {id:?} does not exist."),
                    "Use fast-forward note list to find note IDs.",
                )
            })
    }

    fn unique_note_indices<'a>(
        &self,
        ids: &'a [String],
    ) -> Result<BTreeMap<&'a String, (usize, usize, usize)>, CommandError> {
        let mut notes = BTreeMap::new();
        for id in ids {
            if notes.insert(id, self.note_index(id)?).is_some() {
                return Err(CommandError::new(
                    "invalid_argument",
                    format!("duplicate note ID {id:?}."),
                    "Pass each note ID once.",
                ));
            }
        }
        Ok(notes)
    }

    fn fix_scale(
        &mut self,
        track: String,
        ids: &[String],
        round: Round,
    ) -> Result<Outcome, CommandError> {
        let scale = self.require_scale()?;
        let owner = self.pitched_track(&track)?;
        let mut sources: Vec<_> = if ids.is_empty() {
            owner
                .clips
                .iter()
                .enumerate()
                .flat_map(|(clip, c)| (0..c.notes.len()).map(move |index| (clip, index)))
                .collect()
        } else {
            self.unique_note_indices(ids)?
                .into_iter()
                .map(|(id, (t, clip, index))| {
                    let actual = self.tracks[t].id();
                    if actual != track {
                        return Err(CommandError::new(
                            "invalid_command",
                            format!("Note {id} belongs to {actual}, not {track}."),
                            "Pass only note IDs on the track you want to fix.",
                        ));
                    }
                    Ok((clip, index))
                })
                .collect::<Result<_, _>>()?
        };
        sources.sort_unstable();
        let mut fixed = Vec::new();
        let mut kept = Vec::new();
        let mut pitches_by_clip = BTreeMap::<_, Vec<_>>::new();
        for (clip, index) in sources {
            let note = &owner.clips[clip].notes[index];
            let from = note.pitch.midi();
            let to = scale.snap(from, round);
            if to != from {
                fixed.push(SnappedNote {
                    note: note.id.clone(),
                    from: pitch_name(from),
                    to: pitch_name(to),
                });
                pitches_by_clip
                    .entry(clip)
                    .or_default()
                    .push((index, Pitch::from_midi(to)));
            } else if !ids.is_empty() {
                kept.push(note.id.clone());
            }
        }
        if fixed.is_empty() {
            return Err(CommandError::new(
                "nothing_to_fix",
                format!("No off-scale notes on {track}."),
                format!("fast-forward scale check {track}"),
            ));
        }
        let owner = self.track_mut(&track)?;
        for (clip, pitches) in pitches_by_clip {
            owner.clips[clip].set_note_pitches(pitches);
        }
        Ok(Outcome::ScaleFix {
            track,
            round,
            fixed,
            kept,
        })
    }

    fn copy_notes(
        &mut self,
        ids: &[String],
        to: Ticks,
        clip: Option<&str>,
    ) -> Result<Outcome, CommandError> {
        let mut sources: Vec<_> = self.unique_note_indices(ids)?.into_values().collect();
        // Stored note indices are already ordered by start, pitch, then ID within a clip.
        sources.sort_unstable();
        let &(source_track, source_clip, first) = sources.first().expect("validated nonempty IDs");
        if sources
            .iter()
            .any(|&(track, clip, _)| (track, clip) != (source_track, source_clip))
        {
            return Err(CommandError::new(
                "invalid_argument",
                "notes are in different clips.",
                "Copy from one clip at a time.",
            ));
        }
        let source = &self.tracks[source_track].clips[source_clip];
        let (track, index) =
            clip.map_or(Ok((source_track, source_clip)), |id| self.clip_index(id))?;
        let clips = &self.note_track(self.tracks[track].id())?.clips;
        let dest = &clips[index];
        let next_start = clips.get(index + 1).map(Clip::start);
        let (lo, hi) = editable_range(dest, next_start);
        let offset = to.minus(source.notes[first].start);
        let mut end = dest.window_end();
        let mut counter = self.next_id.note;
        let mut copies = Vec::with_capacity(sources.len());
        let mut notes = Vec::with_capacity(sources.len());
        for (_, _, index) in sources {
            let mut copy = source.notes[index].clone();
            copy.start = copy.start.plus(offset);
            if copy.start < lo || hi.is_some_and(|hi| copy.start >= hi) {
                let range = hi.map_or_else(
                    || format!("from beat {} onward", lo.beats()),
                    |hi| format!("beats [{}, {})", lo.beats(), hi.beats()),
                );
                return Err(CommandError::new(
                    "outside_clip",
                    format!(
                        "copy of note {} cannot start at beat {}: clip {} accepts starts {range}.",
                        copy.id,
                        copy.start.beats(),
                        dest.id
                    ),
                    "Paste inside the clip.",
                ));
            }
            if copy.start > Ticks::INPUT_LIMIT {
                return Err(CommandError::new(
                    "invalid_start",
                    format!(
                        "copy of note {} would start beyond the beat limit.",
                        copy.id
                    ),
                    "Choose an earlier start.",
                ));
            }
            copy.id = next_id(&mut counter, 'n')?;
            notes.push(copy.id.clone());
            end = end.max(copy.end());
            copies.push(copy);
        }
        let dest = &mut Arc::make_mut(&mut self.tracks[track]).clips[index];
        dest.set_window_end(dest.end_to_fit(end, next_start));
        dest.notes.extend(copies);
        dest.notes.sort_unstable_by(Note::order);
        self.next_id.note = counter;
        Ok(Outcome::Notes { notes })
    }

    fn remove_notes(&mut self, ids: &[String]) -> Result<(), CommandError> {
        let remove = self.unique_note_indices(ids)?;
        for track in &mut self.tracks {
            if track
                .stored_notes()
                .any(|note| remove.contains_key(&note.id))
            {
                for clip in &mut Arc::make_mut(track).clips {
                    clip.notes.retain(|note| !remove.contains_key(&note.id));
                }
            }
        }
        Ok(())
    }

    fn move_note_starts(
        &mut self,
        ids: &[String],
        action: &str,
        find_start: impl Fn(Ticks, (Ticks, Option<Ticks>)) -> Ticks,
    ) -> Result<(), CommandError> {
        let mut starts_by_clip = BTreeMap::<_, Vec<_>>::new();
        // Resolve every start before editing any clip, so an error cannot leave partial changes.
        for (id, (track, clip, index)) in self.unique_note_indices(ids)? {
            let clips = &self.tracks[track].clips;
            let range = editable_range(&clips[clip], clips.get(clip + 1).map(Clip::start));
            let new_start = find_start(clips[clip].notes[index].start, range);
            if new_start > Ticks::INPUT_LIMIT {
                return Err(CommandError::new(
                    "invalid_start",
                    format!("{action} note {id} would move it beyond the beat limit."),
                    "Choose a smaller grid or amount.",
                ));
            }
            // Even an unchanged start can need room after a neighbouring clip is removed.
            starts_by_clip
                .entry((track, clip))
                .or_default()
                .push((index, new_start));
        }
        for ((track, clip), starts) in starts_by_clip {
            let clips = &mut Arc::make_mut(&mut self.tracks[track]).clips;
            let next_start = clips.get(clip + 1).map(Clip::start);
            let clip = &mut clips[clip];
            let mut end = clip.window_end();
            for (index, start) in starts {
                let note = &mut clip.notes[index];
                note.start = start;
                end = end.max(note.end());
            }
            clip.set_window_end(clip.end_to_fit(end, next_start));
            clip.notes.sort_unstable_by(Note::order);
        }
        Ok(())
    }

    /// Lists notes whose starts fall in the half-open range `[from, to)`.
    ///
    /// # Errors
    /// Returns an error if the track is not a note track or the beat range is invalid.
    pub fn notes_in(
        &self,
        track: &str,
        from: Option<Ticks>,
        to: Option<Ticks>,
    ) -> Result<impl Iterator<Item = &Note>, CommandError> {
        check_range(from, to)?;
        Ok(self
            .note_track(track)?
            .notes()
            .into_iter()
            .filter(move |note| note.starts_in(from, to)))
    }

    /// Finds a track by its command-facing ID.
    ///
    /// # Errors
    /// Returns an error if the track does not exist.
    pub fn track(&self, id: &str) -> Result<&Track, CommandError> {
        Ok(&self.tracks[self.track_index(id)?])
    }

    /// Gets the current song scale or a command error if none is set.
    ///
    /// # Errors
    /// Returns `no_scale` if the project doesn't have a scale.
    pub fn require_scale(&self) -> Result<Scale, CommandError> {
        self.scale.ok_or_else(|| {
            CommandError::new(
                "no_scale",
                "The song has no scale.",
                "fast-forward scale set D minor",
            )
        })
    }

    /// Returns whether the track's sound resolves to a kit.
    pub fn is_kit_track(&self, track: &Track) -> bool {
        track
            .patch()
            .is_some_and(|patch| self.resolve_kit(patch).is_ok())
    }

    /// Finds a note track with a pitched instrument by its command-facing ID.
    ///
    /// # Errors
    /// Returns an error if the track doesn't exist or is an audio or kit track.
    pub fn pitched_track(&self, id: &str) -> Result<&Track, CommandError> {
        let track = self.track(id)?;
        let (kind, hint) = if track.kind() == TrackKind::Audio {
            ("an audio", "Use fast-forward scale detect for audio.")
        } else if self.is_kit_track(track) {
            ("a kit", "Choose a pitched note track.")
        } else {
            return Ok(track);
        };
        Err(CommandError::new(
            "not_pitched",
            format!("{id} is {kind} track."),
            hint,
        ))
    }

    /// Finds a note track by its command-facing ID.
    ///
    /// # Errors
    /// Returns an error if the track does not exist or holds audio.
    pub fn note_track(&self, id: &str) -> Result<&Track, CommandError> {
        Ok(&self.tracks[self.track_index_of_kind(id, TrackKind::Notes)?])
    }

    /// Finds an audio track by its command-facing ID.
    ///
    /// # Errors
    /// Returns an error if the track does not exist or holds notes.
    pub fn audio_track(&self, id: &str) -> Result<&Track, CommandError> {
        Ok(&self.tracks[self.track_index_of_kind(id, TrackKind::Audio)?])
    }

    /// Checks whether an audio clip can be inserted without editing the project.
    ///
    /// # Errors
    /// Returns an error if the track is not an audio track, the clip overlaps, or IDs are exhausted.
    pub fn check_audio_import_slot(
        &self,
        track: &str,
        start: Ticks,
        length: Ticks,
    ) -> Result<(), CommandError> {
        let index = self.track_index_of_kind(track, TrackKind::Audio)?;
        self.clip_insertion_slot(index, start, length)?;
        Ok(())
    }

    fn track_index_of_kind(&self, id: &str, kind: TrackKind) -> Result<usize, CommandError> {
        let index = self.track_index(id)?;
        match (self.tracks[index].kind, kind) {
            (TrackKind::Notes, TrackKind::Notes) | (TrackKind::Audio, TrackKind::Audio) => {
                Ok(index)
            }
            (TrackKind::Audio, TrackKind::Notes) => Err(CommandError::new(
                "audio_track",
                format!("{id} is an audio track; it holds audio clips."),
                "Use a note track, or fast-forward track add NAME for a new one.",
            )),
            (TrackKind::Notes, TrackKind::Audio) => Err(CommandError::new(
                "note_track",
                format!("{id} is a note track; it holds note clips."),
                "Use an audio track, or leave out --track to make one.",
            )),
        }
    }

    pub(super) fn track_index(&self, id: &str) -> Result<usize, CommandError> {
        self.tracks
            .iter()
            .position(|track| track.id == id)
            .ok_or_else(|| {
                let mut names = self
                    .tracks
                    .iter()
                    .map(|t| format!("{} ({})", t.id, t.name))
                    .collect::<Vec<_>>()
                    .join(", ");
                if names.is_empty() {
                    names.push_str("none");
                }
                CommandError::new(
                    "unknown_track",
                    format!("track {id:?} does not exist. Tracks: {names}."),
                    "Pass an existing track ID, or add a track first.",
                )
            })
    }
}

fn track_slot(position: usize, last: usize) -> Result<usize, CommandError> {
    if !(1..=last).contains(&position) {
        return Err(CommandError::new(
            "invalid_position",
            format!("track position must be from 1 to {last}."),
            "Pass the final position in the track list, counting from 1.",
        ));
    }
    Ok(position - 1)
}

fn positional_track_id(index: usize) -> String {
    format!("t{}", index + 1)
}

fn empty_track(index: usize, name: Option<String>, kind: TrackKind, patch: String) -> Track {
    Track {
        identity: TrackIdentity::default(),
        name: name.unwrap_or_else(|| positional_track_id(index)),
        // No existing detector can refer to the new track before renumbering.
        id: String::new(),
        kind,
        input_channel: None,
        volume_db: 0.0,
        muted: false,
        pan: 0.0,
        soloed: false,
        sends: Vec::new(),
        automation: Vec::new(),
        inserts: Vec::new(),
        patch: TrackSound::Native(patch),
        clips: Vec::new(),
    }
}

pub(super) fn next_id(counter: &mut u64, prefix: char) -> Result<String, CommandError> {
    let id = *counter;
    *counter = id.checked_add(1).ok_or_else(|| {
        CommandError::new(
            "id_exhausted",
            "no more IDs are available.",
            "Start a new project.",
        )
    })?;
    Ok(format!("{prefix}{id}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_follow_the_sound_revision_through_undo_and_redo() {
        let mut doc = Document::new(Project::new("song"));
        doc.execute(Command::TrackAdd {
            name: None,
            patch: None,
            audio: false,
            position: None,
        })
        .unwrap();
        doc.execute(Command::TrackPlugin {
            track: "t1".into(),
            plugin: "ff.fixture".into(),
        })
        .unwrap();
        let before = Arc::clone(&doc.project().tracks()[0]);
        doc.capture_clap_state(&before, &Arc::from([1]));

        doc.execute(Command::PluginParamSet {
            target: "t1".into(),
            param: "Level".into(),
            value: "0.25".into(),
            text: false,
            state: Some(crate::PreparedClapEdit {
                bytes: Arc::from([2]),
                reply: serde_json::Value::Null,
            }),
        })
        .unwrap();
        let after = Arc::clone(&doc.project().tracks()[0]);
        assert_eq!(after.key(), before.key());
        assert!(after.same_clap_assignment(&before));
        assert!(!after.same_clap_revision(&before));

        doc.execute(Command::TrackVolume {
            track: "t1".into(),
            db: -6.0,
        })
        .unwrap();
        assert!(doc.project().tracks()[0].same_clap_revision(&after));
        // The live capture still addresses this revision when its public ID changes.
        Arc::make_mut(&mut doc.project.tracks[0]).id = "t2".into();
        doc.capture_clap_state(&after, &Arc::from([3]));
        let state = |doc: &Document| doc.project().tracks()[0].clap_state().unwrap()[0];
        assert_eq!(state(&doc), 3);
        doc.undo().unwrap();
        assert_eq!(state(&doc), 3);
        doc.undo().unwrap();
        assert_eq!(doc.project().tracks()[0].key(), before.key());
        assert_eq!(state(&doc), 1);
        doc.capture_clap_state(&before, &Arc::from([4]));
        doc.redo().unwrap();
        assert_eq!(doc.project().tracks()[0].key(), before.key());
        assert_eq!(state(&doc), 3);

        let saved = serde_json::to_value(doc.project()).unwrap();
        assert!(saved["tracks"][0].get("identity").is_none());
        let loaded: Project = serde_json::from_value(saved).unwrap();
        assert_eq!(&loaded, doc.project());
        assert_ne!(loaded.tracks()[0].key(), before.key());
        doc.redo().unwrap();
        let moved = doc.project().track("t2").unwrap();
        assert_eq!(moved.key(), before.key());
        assert_eq!(moved.clap_state().unwrap()[0], 3);
    }
}
