use std::{
    path::{Path, PathBuf},
    sync::{Arc, RwLock, mpsc},
    thread,
};

use anyhow::{Context, Result};
use ff_core::{Command, Document, Kind, Project};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Reply, Request, RequestError, query};

/// The running project's identity and edit history.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Status {
    /// Location of the project, if it has one.
    pub project_path: Option<PathBuf>,
    /// Name of the project.
    pub name: String,
    /// Current revision of the document.
    pub revision: u64,
    /// Whether this revision differs from the saved revision.
    pub dirty: bool,
    /// Number of available undo steps.
    pub undo_depth: usize,
    /// Number of available redo steps.
    pub redo_depth: usize,
    /// Process owning the document.
    pub pid: u32,
}

/// Starts the thread that owns the live project.
#[derive(Debug)]
pub struct Session {
    document: Document,
    project_path: Option<PathBuf>,
    saved_revision: u64,
    quit: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Snapshot {
    pub(crate) project: Arc<Project>,
    pub(crate) status: Status,
}

type Callback = Box<dyn Fn(&Status) + Send>;
enum Message {
    Execute(Request, mpsc::SyncSender<Reply>),
    Subscribe(Callback),
}

/// A cloneable connection to the document owner.
#[derive(Clone, Debug)]
pub struct SessionHandle {
    send: mpsc::Sender<Message>,
    snapshot: Arc<RwLock<Snapshot>>,
}

impl Session {
    /// Loads the given project, or starts with an empty project, then spawns its owner.
    ///
    /// # Errors
    /// Returns an error if the file cannot be loaded or the thread cannot be spawned.
    pub fn start(project_path: Option<PathBuf>) -> Result<SessionHandle> {
        let project_path = project_path.map(std::path::absolute).transpose()?;
        let project = project_path
            .as_deref()
            .map_or_else(|| Ok(Project::new("Untitled")), load)?;
        let mut session = Self {
            document: Document::new(project),
            project_path,
            saved_revision: 0,
            quit: false,
        };
        let snapshot = Arc::new(RwLock::new(session.snapshot()));
        let published = Arc::clone(&snapshot);
        let (send, receive) = mpsc::channel();
        thread::Builder::new()
            .name("ff-session".into())
            .spawn(move || {
                let mut callbacks: Vec<Callback> = Vec::new();
                for message in receive {
                    match message {
                        Message::Subscribe(callback) => callbacks.push(callback),
                        Message::Execute(request, reply) => {
                            let before = session.status();
                            let opening =
                                matches!(&request, Request::Command(Command::Open { .. }));
                            let result = session.execute(request);
                            let after = session.status();
                            let changed =
                                before != after || (opening && result.is_ok()) || session.quit;
                            if changed {
                                let next = session.snapshot();
                                *published
                                    .write()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner) = next;
                                for callback in &callbacks {
                                    callback(&after);
                                }
                            }
                            let _sent = reply.send(Reply {
                                result,
                                revision: after.revision,
                            });
                            if session.quit {
                                break;
                            }
                        }
                    }
                }
            })?;
        Ok(SessionHandle { send, snapshot })
    }

    fn status(&self) -> Status {
        let (undo_depth, redo_depth) = self.document.history_depths();
        Status {
            project_path: self.project_path.clone(),
            name: self.document.project().name().into(),
            revision: self.document.revision(),
            dirty: self.dirty(),
            undo_depth,
            redo_depth,
            pid: std::process::id(),
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            project: Arc::new(self.document.project().clone()),
            status: self.status(),
        }
    }

    fn dirty(&self) -> bool {
        self.document.revision() != self.saved_revision
    }

    fn execute(&mut self, request: Request) -> Result<Value, RequestError> {
        let command = match request {
            Request::Batch(commands) => {
                return Ok(json!(self.document.execute_numbered_batch(commands)?));
            }
            Request::Command(command) => command,
        };
        match command {
            Command::Undo => Ok(json!(self.document.undo()?)),
            Command::Redo => Ok(json!(self.document.redo()?)),
            Command::Save { file } => {
                let file = self.path(file)?;
                self.document
                    .project()
                    .save(&file)
                    .with_context(|| format!("could not save {}", file.display()))?;
                self.saved_revision = self.document.revision();
                self.project_path = Some(file);
                Ok(json!({"command":"save"}))
            }
            Command::Open { file, discard } => {
                self.guard(discard, "--discard")?;
                let file = self.path(file)?;
                self.document = Document::new(load(&file)?);
                self.saved_revision = 0;
                self.project_path = Some(file);
                Ok(json!({"command":"open"}))
            }
            Command::Quit { force } => {
                self.guard(force, "--force")?;
                self.quit = true;
                Ok(json!({"command":"quit"}))
            }
            edit if edit.spec().kind == Kind::Edit => Ok(json!(self.document.execute(edit)?)),
            other => Err(RequestError::new(
                "invalid_command",
                format!("cannot execute {} on the document.", other.spec().name),
                "Pass an edit or session command.",
            )),
        }
    }

    fn path(&self, file: Option<String>) -> Result<PathBuf, RequestError> {
        let file = file
            .map(PathBuf::from)
            .or_else(|| self.project_path.clone())
            .ok_or_else(|| {
                RequestError::new(
                    "no_project_path",
                    "no project path. Pass a path.",
                    "Pass a project filename.",
                )
            })?;
        Ok(std::path::absolute(file).map_err(anyhow::Error::from)?)
    }

    fn guard(&self, discard: bool, switch: &str) -> Result<(), RequestError> {
        if self.dirty() && !discard {
            return Err(RequestError::new(
                "unsaved_changes",
                format!("unsaved changes. Save first or use {switch}."),
                "Use ff save to keep your changes.",
            ));
        }
        Ok(())
    }
}

pub(crate) fn load(path: &Path) -> Result<Project> {
    Project::load(path).with_context(|| format!("could not load {}", path.display()))
}

impl SessionHandle {
    /// Executes edits on the owner thread and queries on the calling thread.
    pub fn execute(&self, request: Request) -> Reply {
        if let Request::Command(command) = &request {
            if matches!(command, Command::Status) {
                let status = self.status();
                return Reply {
                    revision: status.revision,
                    result: serde_json::to_value(status)
                        .map_err(|error| RequestError::from(anyhow::Error::from(error))),
                };
            }
            if query::handles(command) {
                let view = self.view();
                return Reply {
                    revision: view.status.revision,
                    result: query::execute(
                        &view.project,
                        view.status.project_path.as_deref(),
                        view.status.revision,
                        command,
                    )
                    .map_err(RequestError::from),
                };
            }
        }
        let (send, receive) = mpsc::sync_channel(1);
        if self.send.send(Message::Execute(request, send)).is_ok()
            && let Ok(reply) = receive.recv()
        {
            return reply;
        }
        Reply {
            result: Err(RequestError::new(
                "session_closed",
                "the session has ended.",
                "Start a session with ff serve.",
            )),
            revision: self.status().revision,
        }
    }

    /// Returns a stable view of the current project.
    pub fn snapshot(&self) -> Arc<Project> {
        self.view().project
    }

    /// Returns the current project's status.
    pub fn status(&self) -> Status {
        self.view().status
    }

    /// Registers a callback after any project revision or status change.
    /// The callback runs on the owner thread and must not execute commands or panic.
    pub fn subscribe(&self, callback: impl Fn(&Status) + Send + 'static) {
        let _sent = self.send.send(Message::Subscribe(Box::new(callback)));
    }

    pub(crate) fn view(&self) -> Snapshot {
        self.snapshot
            .read()
            .expect("snapshot writer holds no user code")
            .clone()
    }
}
