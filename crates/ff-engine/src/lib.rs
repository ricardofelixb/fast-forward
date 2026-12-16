//! Live project ownership and the command protocol.
#![forbid(unsafe_code)]

pub mod audio;
mod click;
pub mod controller;
mod edits;
mod folders;
mod history;
pub mod input;
pub mod ipc;
pub mod live;
pub mod media;
pub mod midi;
mod preset_folders;
pub mod query;
mod query_wav;
mod recorder;
mod session;
pub mod sound_library;
mod transport;

pub use controller::{
    Controller, ControllerOptions, ControllerState, ControllerStatus, Knob, KnobMap, UiKey, UiLink,
    UiRequest,
};
pub use edits::{execute_batch, execute_edit};
pub use folders::music_folder;
pub use session::{
    AbStatus, HumBindingChange, HumMode, HumReason, HumStatus, Session, SessionHandle, Status,
};

use ff_core::{Command, CommandError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A command or a batch retaining its source line numbers.
#[derive(Debug)]
pub enum Request {
    /// An individual command.
    Command(Command),
    /// Edit commands to apply as one transaction.
    Batch(Vec<(usize, Command)>),
}

impl From<Command> for Request {
    fn from(command: Command) -> Self {
        Self::Command(command)
    }
}

/// The result of a request and the revision it ran against.
#[derive(Debug)]
pub struct Reply {
    /// The result data or the error explaining why the request failed.
    pub result: Result<Value, RequestError>,
    /// Project revision for a successful request.
    pub revision: u64,
    /// Committed solo state for a successful `track solo`, separate from its JSON result.
    pub soloed: Option<bool>,
    /// Committed limiter state for a successful `master limiter`.
    pub limiter: Option<bool>,
}

/// A command error that can cross a process boundary.
#[derive(Debug, Serialize, Deserialize, thiserror::Error)]
#[error("{message}")]
pub struct RequestError {
    /// Machine-readable error code.
    pub code: String,
    /// What went wrong.
    pub message: String,
    /// How to correct the request.
    pub hint: String,
    /// Additional machine-readable information for this error, if available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

impl RequestError {
    fn new(code: &str, message: impl Into<String>, hint: &str) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            hint: hint.into(),
            details: None,
        }
    }
}

impl From<CommandError> for RequestError {
    fn from(error: CommandError) -> Self {
        Self::from(&error)
    }
}

impl From<&CommandError> for RequestError {
    fn from(error: &CommandError) -> Self {
        Self {
            details: error.details().cloned(),
            ..Self::new(error.code(), error.message(), error.hint())
        }
    }
}

impl From<anyhow::Error> for RequestError {
    fn from(error: anyhow::Error) -> Self {
        match error.downcast::<CommandError>() {
            Ok(error) => error.into(),
            Err(error) => Self::new(
                "cli_error",
                format!("{error:#}"),
                "Use --help for command usage.",
            ),
        }
    }
}
