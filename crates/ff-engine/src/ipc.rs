//! User-local Unix socket and newline-delimited JSON protocol.

use std::{
    env,
    fs::{self, DirBuilder, File, Permissions},
    io::{self, BufRead, BufReader, Write},
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use ff_core::Command;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Reply, Request, RequestError, SessionHandle, Status};

fn uid() -> Result<u32> {
    fs::read_to_string("/proc/self/status")?
        .lines()
        .find_map(|line| line.strip_prefix("Uid:")?.split_whitespace().nth(1))
        .context("could not determine the effective user ID")?
        .parse()
        .map_err(Into::into)
}

/// Finds the socket for this user's session.
///
/// # Errors
/// Returns an error if the fallback directory is needed and the user ID cannot be read.
pub fn socket_path() -> Result<PathBuf> {
    let directory =
        if let Some(runtime) = env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
            PathBuf::from(runtime).join("fast-forward")
        } else {
            PathBuf::from(format!("/tmp/fast-forward-{}", uid()?))
        };
    Ok(std::path::absolute(directory)?.join("ff.sock"))
}

fn check_directory(directory: &Path, metadata: &fs::Metadata) -> Result<()> {
    ensure!(
        metadata.is_dir() && metadata.uid() == uid()? && metadata.mode() & 0o777 == 0o700,
        "the socket directory must be owned by the current user with mode 0700: {}",
        directory.display()
    );
    Ok(())
}

/// Connects only through a socket directory private to the current user.
///
/// # Errors
/// Returns an error if the directory is unsafe or the connection fails for a reason other
/// than an absent server.
pub fn connect() -> Result<Option<UnixStream>> {
    let socket = socket_path()?;
    let directory = socket
        .parent()
        .context("the socket needs a parent directory")?;
    match fs::symlink_metadata(directory) {
        Ok(metadata) => check_directory(directory, &metadata)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    match UnixStream::connect(&socket) {
        Ok(stream) => Ok(Some(stream)),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            Ok(None)
        }
        Err(error) => {
            Err(error).with_context(|| format!("could not connect to {}", socket.display()))
        }
    }
}

/// A listener with exclusive ownership of its socket path.
#[derive(Debug)]
pub struct Server {
    shutdown: Arc<Shutdown>,
    listener: UnixListener,
}

/// Stops an IPC listener from another thread.
#[derive(Debug)]
pub struct Shutdown {
    socket: PathBuf,
    stopped: AtomicBool,
    quit_reply: Mutex<()>,
}

impl Shutdown {
    /// Wake and stop the listener, waiting for any accepted IPC quit reply to be written.
    pub fn stop(&self) {
        let _reply = self.lock_quit_reply();
        self.wake();
    }

    fn lock_quit_reply(&self) -> MutexGuard<'_, ()> {
        self.quit_reply
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn wake(&self) {
        if !self.stopped.swap(true, Ordering::Relaxed) {
            drop(UnixStream::connect(&self.socket));
        }
    }
}

impl Server {
    /// Binds a private socket, replacing an unresponsive socket from a prior run.
    ///
    /// # Errors
    /// Returns an error if a server is already present or the path cannot be secured or bound.
    pub fn bind(socket: &Path) -> Result<Self> {
        let directory = socket
            .parent()
            .context("the socket needs a parent directory")?;
        match DirBuilder::new().mode(0o700).create(directory) {
            Ok(()) => fs::set_permissions(directory, Permissions::from_mode(0o700))?,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(error) => return Err(error.into()),
        }
        check_directory(directory, &fs::symlink_metadata(directory)?)?;
        // Serialize removal of stale sockets and binding, including simultaneous launches.
        let lock = File::open(directory)?;
        lock.lock()?;
        match UnixStream::connect(socket) {
            Ok(stream) => {
                stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                stream.set_write_timeout(Some(Duration::from_secs(2)))?;
                let status: Status =
                    serde_json::from_value(send(stream, &Command::Status.into())?.result?)?;
                bail!("Fast Forward is already running (pid {}).", status.pid);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                ensure!(
                    fs::symlink_metadata(socket)?.file_type().is_socket(),
                    "not a socket: {}",
                    socket.display()
                );
                fs::remove_file(socket)?;
            }
            Err(error) => return Err(error.into()),
        }
        let server = Self {
            listener: UnixListener::bind(socket)?,
            shutdown: Arc::new(Shutdown {
                socket: socket.to_path_buf(),
                stopped: AtomicBool::new(false),
                quit_reply: Mutex::new(()),
            }),
        };
        fs::set_permissions(socket, Permissions::from_mode(0o600))?;
        Ok(server)
    }

    /// Gets a handle to stop the listener after a local window closes.
    pub fn shutdown_handle(&self) -> Arc<Shutdown> {
        Arc::clone(&self.shutdown)
    }

    /// Accepts clients until a successful quit reply or a call to [`Shutdown::stop`].
    ///
    /// # Errors
    /// Returns an error if the listener cannot accept a connection.
    pub fn run(self, session: &SessionHandle) -> Result<()> {
        for peer in self.listener.incoming() {
            if self.shutdown.stopped.load(Ordering::Relaxed) {
                return Ok(());
            }
            let (peer, session, shutdown) = (peer?, session.clone(), self.shutdown_handle());
            drop(thread::Builder::new().spawn(move || connection(peer, &session, &shutdown)));
        }
        Ok(())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        drop(fs::remove_file(&self.shutdown.socket));
    }
}

fn connection(stream: UnixStream, session: &SessionHandle, shutdown: &Shutdown) -> Result<()> {
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    loop {
        line.clear();
        reader.read_until(b'\n', &mut line)?;
        if line.last() != Some(&b'\n') {
            return Ok(());
        }
        let mut quit_reply = None;
        let (reply, quitting) = match decode(&line) {
            Ok(request) => {
                let quit = matches!(request, Request::Command(Command::Quit { .. }));
                if quit {
                    // Don't let a window reacting to Quit stop IPC before this peer gets its reply.
                    reader
                        .get_ref()
                        .set_write_timeout(Some(Duration::from_secs(2)))?;
                    quit_reply = Some(shutdown.lock_quit_reply());
                }
                let reply = session.execute(request);
                (reply, quit)
            }
            Err(error) => (
                Reply {
                    result: Err(error),
                    revision: session.status().revision,
                    soloed: None,
                    limiter: None,
                },
                false,
            ),
        };
        let stopping = quitting && reply.result.is_ok();
        let response = match reply.result {
            Ok(result) => {
                let mut response =
                    json!({"ok": true, "result": result, "revision": reply.revision});
                if let Some(soloed) = reply.soloed {
                    response["soloed"] = json!(soloed);
                }
                if let Some(limiter) = reply.limiter {
                    response["limiter"] = json!(limiter);
                }
                response
            }
            Err(error) => json!({"ok": false, "error": error}),
        };
        let sent = write_line(reader.get_mut(), &response);
        if stopping {
            shutdown.wake();
        }
        drop(quit_reply);
        if stopping {
            return sent;
        }
        sent?;
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchArgs {
    commands: Vec<Value>,
    lines: Option<Vec<usize>>,
}

fn decode(line: &[u8]) -> Result<Request, RequestError> {
    let value: Value = serde_json::from_slice(line).map_err(|error| {
        RequestError::new(
            "invalid_json",
            error.to_string(),
            "Send one JSON command per line.",
        )
    })?;
    if value["cmd"] != "batch" {
        return Ok(Command::parse_wire(value)?.into());
    }
    let invalid = |message| {
        RequestError::new(
            "invalid_batch",
            message,
            "Pass edit commands in args.commands.",
        )
    };
    let BatchArgs { commands, lines } =
        serde_json::from_value(value["args"].clone()).map_err(|err| invalid(err.to_string()))?;
    if lines
        .as_ref()
        .is_some_and(|lines| lines.len() != commands.len())
    {
        return Err(invalid("line numbers must match commands".into()));
    }
    commands
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            let number = lines.as_ref().map_or(index + 1, |lines| lines[index]);
            let name = value["cmd"].as_str().unwrap_or("batch").to_owned();
            let command =
                Command::parse_wire(value).map_err(|error| error.at_line(number, &name))?;
            Ok((number, command))
        })
        .collect::<Result<_, RequestError>>()
        .map(Request::Batch)
}

fn write_line(stream: &mut UnixStream, value: &Value) -> Result<()> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    Ok(())
}

/// Sends one request over an open Unix socket and reads its reply.
///
/// # Errors
/// Returns an error on transport errors or an invalid response.
pub fn send(mut stream: UnixStream, request: &Request) -> Result<Reply> {
    let value = match request {
        Request::Command(command) => serde_json::to_value(command)?,
        Request::Batch(commands) => {
            let (lines, commands): (Vec<_>, Vec<_>) = commands
                .iter()
                .map(|(line, command)| (*line, command))
                .unzip();
            json!({"cmd":"batch", "args":{"commands":commands, "lines":lines}})
        }
    };
    write_line(&mut stream, &value)?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    let value: Value = serde_json::from_str(&line).context("invalid reply from Fast Forward")?;
    if value["ok"] == true {
        Ok(Reply {
            result: Ok(value["result"].clone()),
            revision: value["revision"]
                .as_u64()
                .context("reply is missing its revision")?,
            soloed: value["soloed"].as_bool(),
            limiter: value["limiter"].as_bool(),
        })
    } else {
        Ok(Reply {
            result: Err(serde_json::from_value(value["error"].clone())?),
            revision: 0,
            soloed: None,
            limiter: None,
        })
    }
}
