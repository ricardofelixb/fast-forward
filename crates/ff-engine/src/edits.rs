use std::path::Path;

use ff_core::{Command, CommandError, Document, Outcome, Project};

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
    execute_edit_with(document, command, dir, |_, _| Ok(()))
}

pub(crate) fn execute_edit_with(
    document: &mut Document,
    command: Command,
    dir: Option<&Path>,
    mut assign: impl FnMut(&str, &str) -> Result<(), CommandError>,
) -> Result<Outcome, CommandError> {
    if let Some((kind, reference)) = sound_library::removal(&command) {
        sound_library::remove(kind, reference)?;
        return Ok(Outcome::Changed {
            command: command.spec().name,
        });
    }
    document.execute_with(command, |project, command| {
        prepare(project, command, dir, &mut assign)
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
    execute_batch_with(document, commands, dir, |_, _| Ok(()))
}

pub(crate) fn execute_batch_with(
    document: &mut Document,
    commands: Vec<(usize, Command)>,
    dir: Option<&Path>,
    mut assign: impl FnMut(&str, &str) -> Result<(), CommandError>,
) -> Result<Outcome, CommandError> {
    document.execute_numbered_batch_with(commands, |project, command| {
        if sound_library::removal(command).is_some() {
            return Err(CommandError::new(
                "library_remove_batch",
                "Library sounds cannot be removed in a batch.",
                "Run the remove command separately.",
            ));
        }
        prepare(project, command, dir, &mut assign)
    })
}

fn prepare(
    project: &mut Project,
    command: &mut Command,
    dir: Option<&Path>,
    assign: &mut impl FnMut(&str, &str) -> Result<(), CommandError>,
) -> Result<(), CommandError> {
    sound_library::prepare(project, command)?;
    if let Command::TrackPlugin { track, plugin } = command
        && project.note_track(track)?.clap_id() != Some(plugin)
    {
        assign(track, plugin)?;
    }
    media::prepare_for_project(command, dir, project)
}
