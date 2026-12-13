use std::path::Path;

use ff_core::{Command, CommandError, Document, EditPhase, GestureId, Outcome};

use crate::{media, sound_library};

/// Prepares and applies an edit on the same staged project.
///
/// # Errors
/// Returns an error if preparation or the edit fails.
pub fn execute_edit(
    document: &mut Document,
    command: Command,
    dir: Option<&Path>,
) -> Result<Outcome, CommandError> {
    execute_edit_with(document, command, dir, None, prepare_sound)
}

pub(crate) fn execute_edit_with(
    document: &mut Document,
    command: Command,
    dir: Option<&Path>,
    gesture: Option<GestureId>,
    mut prepare: impl FnMut(EditPhase<'_>) -> Result<(), CommandError>,
) -> Result<Outcome, CommandError> {
    if let Some((kind, reference)) = sound_library::removal(&command) {
        sound_library::remove(kind, reference)?;
        return Ok(Outcome::Changed {
            command: command.spec().name,
        });
    }
    document.execute_with_gesture(command, gesture, |phase| {
        prepare_media(phase, dir, &mut prepare)
    })
}

/// Applies a batch, preparing each edit against the project at its line in the batch.
///
/// # Errors
/// Returns the first failed line. Earlier audio copies may remain in the project folder.
pub fn execute_batch(
    document: &mut Document,
    commands: Vec<(usize, Command)>,
    dir: Option<&Path>,
) -> Result<Outcome, CommandError> {
    execute_batch_with(document, commands, dir, None, prepare_sound)
}

pub(crate) fn execute_batch_with(
    document: &mut Document,
    commands: Vec<(usize, Command)>,
    dir: Option<&Path>,
    gesture: Option<GestureId>,
    mut prepare: impl FnMut(EditPhase<'_>) -> Result<(), CommandError>,
) -> Result<Outcome, CommandError> {
    document.execute_numbered_batch_with_gesture(commands, gesture, |phase| {
        if let EditPhase::Command(_, command) = &phase
            && sound_library::removal(command).is_some()
        {
            return Err(CommandError::new(
                "library_remove_batch",
                "Library sounds cannot be removed in a batch.",
                "Run the remove command separately.",
            ));
        }
        prepare_media(phase, dir, &mut prepare)
    })
}

fn prepare_sound(phase: EditPhase<'_>) -> Result<(), CommandError> {
    match phase {
        EditPhase::Command(project, command) => {
            sound_library::prepare(project, command, |_, _, _| None)
        }
        EditPhase::Commit { .. } => Ok(()),
    }
}

fn prepare_media(
    phase: EditPhase<'_>,
    dir: Option<&Path>,
    prepare: &mut impl FnMut(EditPhase<'_>) -> Result<(), CommandError>,
) -> Result<(), CommandError> {
    match phase {
        EditPhase::Command(project, command) => {
            prepare(EditPhase::Command(project, command))?;
            media::prepare_for_project(command, dir, project)
        }
        commit @ EditPhase::Commit { .. } => prepare(commit),
    }
}
