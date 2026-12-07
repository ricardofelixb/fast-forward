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
    document.execute_with(command, |project, command| prepare(project, command, dir))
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
    document
        .execute_numbered_batch_with(commands, |project, command| prepare(project, command, dir))
}

fn prepare(
    project: &mut Project,
    command: &mut Command,
    dir: Option<&Path>,
) -> Result<(), CommandError> {
    sound_library::prepare(project, command)?;
    media::prepare_for_project(command, dir, project)
}
