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
    playing_live: bool,
) -> Result<Outcome, CommandError> {
    if let Some((kind, reference)) = sound_library::removal(&command) {
        sound_library::remove(kind, reference)?;
        return Ok(Outcome::Changed {
            command: command.spec().name,
        });
    }
    document.execute_with(command, |project, command| {
        prepare(project, command, dir, playing_live)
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
    playing_live: bool,
) -> Result<Outcome, CommandError> {
    document.execute_numbered_batch_with(commands, |project, command| {
        if sound_library::removal(command).is_some() {
            return Err(CommandError::new(
                "library_remove_batch",
                "Library sounds cannot be removed in a batch.",
                "Run the remove command separately.",
            ));
        }
        prepare(project, command, dir, playing_live)
    })
}

fn prepare(
    project: &mut Project,
    command: &mut Command,
    dir: Option<&Path>,
    playing_live: bool,
) -> Result<(), CommandError> {
    sound_library::prepare(project, command, playing_live)?;
    media::prepare_for_project(command, dir, project)
}
