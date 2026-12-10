use std::{
    cell::Cell,
    io::Read,
    os::{
        fd::{AsRawFd, RawFd},
        unix::net::UnixStream,
    },
    sync::{Mutex, mpsc},
    thread::{self, ThreadId},
};

use clack_extensions::{
    posix_fd::{FdFlags, HostPosixFd},
    timer::{HostTimer, TimerId},
};
use clack_plugin::prelude::*;

const FAILURE: PluginError = PluginError::Message("fixture could not register CLAP host events");
type Setup = (UnixStream, bool, mpsc::Sender<HostEvent>);
static NEXT: Mutex<Option<Setup>> = Mutex::new(None);

/// Observations from the event fixture's plugin callbacks.
#[derive(Debug)]
#[doc(hidden)]
pub enum HostEvent {
    /// Instance initialized on this OS thread.
    Init(ThreadId),
    /// The main thread converted parameter text.
    ParamText,
    /// One application byte was read.
    Read(u8),
    /// Timer tick.
    Tick,
    /// The fd became writable after modifying its interest.
    Write,
    /// The peer closed and the fd reported an error/hangup.
    Error,
    /// Plugin destruction returned its still-open socket.
    Retired(UnixStream),
}

/// Pass a plugin-owned socket to the next event fixture, returning its event receiver.
#[doc(hidden)]
pub fn fixture_socket(socket: UnixStream, keep_registered: bool) -> mpsc::Receiver<HostEvent> {
    let (send, receive) = mpsc::channel();
    *NEXT.lock().expect("fixture socket setup is not poisoned") =
        Some((socket, keep_registered, send));
    receive
}

pub(super) struct Probe {
    socket: Option<UnixStream>,
    keep_registered: bool,
    send: mpsc::Sender<HostEvent>,
    owner: ThreadId,
    timer: TimerId,
    reads: Cell<u8>,
    ticks: Cell<u8>,
}

impl Probe {
    pub(super) fn register(host: HostMainThreadHandle<'_>) -> Result<Self, PluginError> {
        let (socket, keep_registered, send) = NEXT
            .lock()
            .map_err(|_poisoned| FAILURE)?
            .take()
            .ok_or(FAILURE)?;
        socket.set_nonblocking(true).map_err(|_socket| FAILURE)?;
        let fds = host.get_extension::<HostPosixFd>().ok_or(FAILURE)?;
        let timers = host.get_extension::<HostTimer>().ok_or(FAILURE)?;
        let fd = socket.as_raw_fd();
        if fds.register_fd(&host, -1, FdFlags::READ).is_ok()
            || fds.modify_fd(&host, fd, FdFlags::READ).is_ok()
        {
            return Err(FAILURE);
        }
        fds.register_fd(&host, fd, FdFlags::READ)
            .map_err(|_fd| FAILURE)?;
        if fds.register_fd(&host, fd, FdFlags::WRITE).is_ok() {
            return Err(FAILURE);
        }
        let timer = timers.register_timer(&host, 20).map_err(|_timer| FAILURE)?;
        let other = timers
            .register_timer(&host, 60_000)
            .map_err(|_timer| FAILURE)?;
        if timer == other || timers.unregister_timer(&host, other).is_err() {
            return Err(FAILURE);
        }
        let owner = thread::current().id();
        let _sent = send.send(HostEvent::Init(owner));
        Ok(Self {
            socket: Some(socket),
            keep_registered,
            send,
            owner,
            timer,
            reads: Cell::new(0),
            ticks: Cell::new(0),
        })
    }

    pub(super) fn param_text(&self) {
        let _sent = self.send.send(HostEvent::ParamText);
    }

    pub(super) fn on_timer(&self, host: HostMainThreadHandle<'_>, id: TimerId) {
        assert_eq!(thread::current().id(), self.owner);
        assert_eq!(id, self.timer);
        let ticks = self.ticks.get().saturating_add(1);
        self.ticks.set(ticks);
        if ticks == 2 && !self.keep_registered {
            let ext = host
                .get_extension::<HostTimer>()
                .expect("timer support remains available");
            ext.unregister_timer(&host, id)
                .expect("unregister from timer callback");
            assert!(ext.unregister_timer(&host, id).is_err());
        }
        let _sent = self.send.send(HostEvent::Tick);
    }

    pub(super) fn on_fd(
        &self,
        host: HostMainThreadHandle<'_>,
        fd: RawFd,
        flags: FdFlags,
        edit: impl FnOnce(u8),
    ) {
        assert_eq!(thread::current().id(), self.owner);
        let mut socket = self
            .socket
            .as_ref()
            .expect("fixture owns the socket until destruction");
        assert_eq!(fd, socket.as_raw_fd());
        let ext = host
            .get_extension::<HostPosixFd>()
            .expect("fd support remains available");
        if flags == FdFlags::READ {
            let reads = self.reads.get();
            // Keep data pending through two timer ticks to exercise level readiness.
            if reads == 1 && (self.keep_registered || self.ticks.get() < 2) {
                return;
            }
            let mut byte = [0];
            socket.read_exact(&mut byte).expect("one byte is ready");
            self.reads.set(reads + 1);
            if reads == 1 {
                edit(byte[0]);
                ext.modify_fd(&host, fd, FdFlags::WRITE)
                    .expect("modify from fd callback");
            }
            let _sent = self.send.send(HostEvent::Read(byte[0]));
        } else if flags == FdFlags::WRITE {
            ext.modify_fd(&host, fd, FdFlags::ERROR)
                .expect("monitor peer shutdown only");
            let _sent = self.send.send(HostEvent::Write);
        } else {
            assert_eq!(flags, FdFlags::ERROR);
            ext.unregister_fd(&host, fd)
                .expect("unregister from fd callback");
            assert!(ext.unregister_fd(&host, fd).is_err());
            let _sent = self.send.send(HostEvent::Error);
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        assert_eq!(thread::current().id(), self.owner);
        if let Some(socket) = self.socket.take() {
            let _sent = self.send.send(HostEvent::Retired(socket));
        }
    }
}
