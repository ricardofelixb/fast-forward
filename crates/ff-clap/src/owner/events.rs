//! Timer and borrowed-fd registrations on the CLAP owner, never on audio.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    io,
    os::fd::RawFd,
    rc::Rc,
    time::{Duration, Instant},
};

use clack_extensions::{
    posix_fd::{FdFlags, HostPosixFdImpl, PluginPosixFd},
    timer::{HostTimerImpl, PluginTimer, TimerId},
};
use clack_host::prelude::HostError;
use mio::{Interest, Registry, Token, event::Event, unix::SourceFd};

use crate::{Instance, host::Main};

pub(super) const WAKE: Token = Token(0);
pub(super) const IDLE: Duration = Duration::from_millis(2);

pub(super) struct Registrations {
    poll: Registry,
    next_token: usize,
    next_timer: u32,
    fds: BTreeMap<Token, Fd>,
    timers: BTreeMap<u32, Timer>,
}

struct Fd {
    generation: u64,
    raw: RawFd,
    flags: FdFlags,
    interest: Interest,
    rearm: Option<Instant>,
}

struct Timer {
    generation: u64,
    period: Duration,
    deadline: Instant,
}

pub(crate) struct Scope {
    generation: u64,
    registrations: Rc<RefCell<Registrations>>,
}

impl Registrations {
    pub(super) fn new(poll: Registry) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            poll,
            next_token: WAKE.0 + 1,
            next_timer: 0,
            fds: BTreeMap::new(),
            timers: BTreeMap::new(),
        }))
    }

    pub(super) fn remove(&mut self, generation: u64) {
        self.timers
            .retain(|_, timer| timer.generation != generation);
        self.fds.retain(|_, fd| {
            if fd.generation == generation {
                let _deregistered = self.poll.deregister(&mut SourceFd(&fd.raw));
                false
            } else {
                true
            }
        });
    }

    fn token(&mut self) -> io::Result<Token> {
        let token = Token(self.next_token);
        self.next_token = self.next_token.checked_add(1).ok_or_else(missing)?;
        Ok(token)
    }

    fn fd_token(&self, generation: u64, raw: RawFd) -> Option<Token> {
        self.fds.iter().find_map(|(&token, fd)| {
            (fd.generation == generation && fd.raw == raw).then_some(token)
        })
    }

    pub(super) fn ready(&mut self, event: &Event) -> Option<(u64, RawFd, FdFlags)> {
        let fd = self.fds.get_mut(&event.token())?;
        let mut flags = FdFlags::empty();
        flags.set(FdFlags::READ, event.is_readable() || event.is_read_closed());
        flags.set(FdFlags::WRITE, event.is_writable());
        flags.set(
            FdFlags::ERROR,
            event.is_error() || (event.is_read_closed() && event.is_write_closed()),
        );
        flags &= fd.flags;
        if flags.is_empty() {
            return None;
        }
        // Mio uses EPOLLET. Rearm later so unread data fires again without spinning
        // the owner on a perpetually ready descriptor. MOD rechecks Linux readiness.
        fd.rearm = Some(Instant::now() + IDLE);
        Some((fd.generation, fd.raw, flags))
    }

    pub(super) fn due(&self, now: Instant) -> Vec<(u64, u32)> {
        self.timers
            .iter()
            .filter_map(|(&id, timer)| (timer.deadline <= now).then_some((timer.generation, id)))
            .collect()
    }

    pub(super) fn tick(&mut self, id: u32, now: Instant) -> bool {
        let Some(timer) = self.timers.get_mut(&id) else {
            return false;
        };
        timer.deadline = now + timer.period;
        true
    }

    pub(super) fn deadline(&mut self, now: Instant) -> Option<Instant> {
        self.fds.retain(|&token, fd| {
            if fd.rearm.is_some_and(|until| until <= now) {
                fd.rearm = None;
                self.poll
                    .reregister(&mut SourceFd(&fd.raw), token, fd.interest)
                    .is_ok()
            } else {
                true
            }
        });
        self.timers
            .values()
            .map(|timer| timer.deadline)
            .chain(self.fds.values().filter_map(|fd| fd.rearm))
            .min()
    }
}

impl Scope {
    pub(super) fn new(generation: u64, registrations: &Rc<RefCell<Registrations>>) -> Self {
        Self {
            generation,
            registrations: Rc::clone(registrations),
        }
    }

    fn put_fd(&self, fd: RawFd, flags: FdFlags, modify: bool) -> io::Result<()> {
        let interest = match (
            flags.contains(FdFlags::READ),
            flags.contains(FdFlags::WRITE),
        ) {
            (true, true) => Interest::READABLE | Interest::WRITABLE,
            (true, false) => Interest::READABLE,
            (false, true) => Interest::WRITABLE,
            // Linux reports ERR/HUP even without the read/write bits. PRIORITY
            // supplies a nonempty Mio mask without subscribing to normal I/O.
            (false, false) if flags.contains(FdFlags::ERROR) => Interest::PRIORITY,
            (false, false) => return Err(io::ErrorKind::InvalidInput.into()),
        };
        let mut regs = self.registrations.borrow_mut();
        let previous = regs.fd_token(self.generation, fd);
        if modify != previous.is_some() {
            return Err(missing());
        }
        let token = regs.token()?;
        if let Some(old) = previous {
            regs.poll.reregister(&mut SourceFd(&fd), token, interest)?;
            regs.fds.remove(&old);
        } else {
            regs.poll.register(&mut SourceFd(&fd), token, interest)?;
        }
        regs.fds.insert(
            token,
            Fd {
                generation: self.generation,
                raw: fd,
                flags,
                interest,
                rearm: None,
            },
        );
        Ok(())
    }
}

fn missing() -> io::Error {
    io::Error::other("invalid CLAP event registration")
}

impl HostPosixFdImpl for Main<'_> {
    fn register_fd(&self, fd: RawFd, flags: FdFlags) -> Result<(), HostError> {
        self.events
            .as_ref()
            .ok_or_else(missing)?
            .put_fd(fd, flags, false)?;
        Ok(())
    }

    fn modify_fd(&self, fd: RawFd, flags: FdFlags) -> Result<(), HostError> {
        self.events
            .as_ref()
            .ok_or_else(missing)?
            .put_fd(fd, flags, true)?;
        Ok(())
    }

    fn unregister_fd(&self, fd: RawFd) -> Result<(), HostError> {
        let scope = self.events.as_ref().ok_or_else(missing)?;
        let mut regs = scope.registrations.borrow_mut();
        let token = regs.fd_token(scope.generation, fd).ok_or_else(missing)?;
        regs.fds.remove(&token);
        regs.poll.deregister(&mut SourceFd(&fd))?;
        Ok(())
    }
}

impl HostTimerImpl for Main<'_> {
    fn register_timer(&self, period_ms: u32) -> Result<TimerId, HostError> {
        if period_ms == 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidInput).into());
        }
        let scope = self.events.as_ref().ok_or_else(missing)?;
        let mut regs = scope.registrations.borrow_mut();
        let id = regs.next_timer;
        regs.next_timer = id.checked_add(1).ok_or_else(missing)?;
        let period = Duration::from_millis(u64::from(period_ms));
        regs.timers.insert(
            id,
            Timer {
                generation: scope.generation,
                period,
                deadline: Instant::now() + period,
            },
        );
        Ok(TimerId(id))
    }

    fn unregister_timer(&self, id: TimerId) -> Result<(), HostError> {
        let scope = self.events.as_ref().ok_or_else(missing)?;
        let mut regs = scope.registrations.borrow_mut();
        if regs
            .timers
            .get(&id.0)
            .is_none_or(|timer| timer.generation != scope.generation)
        {
            return Err(missing().into());
        }
        regs.timers.remove(&id.0);
        Ok(())
    }
}

impl Instance {
    pub(super) fn on_fd(&mut self, fd: RawFd, flags: FdFlags) {
        let handle = self.0.plugin_handle();
        if let Some(extension) = handle.get_extension::<PluginPosixFd>() {
            extension.on_fd(&handle, fd, flags);
        }
    }

    pub(super) fn on_timer(&mut self, id: u32) {
        let handle = self.0.plugin_handle();
        if let Some(extension) = handle.get_extension::<PluginTimer>() {
            extension.on_timer(&handle, TimerId(id));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::Write,
        os::{fd::AsRawFd, unix::net::UnixStream},
    };

    use mio::{Events, Poll};

    use super::*;

    #[test]
    fn queued_readiness_does_not_survive_descriptor_reuse() {
        let mut poll = Poll::new().unwrap();
        let regs = Registrations::new(poll.registry().try_clone().unwrap());
        let (socket, mut peer) = UnixStream::pair().unwrap();
        let fd = socket.as_raw_fd();
        Scope::new(0, &regs)
            .put_fd(fd, FdFlags::READ, false)
            .unwrap();
        peer.write_all(b"x").unwrap();
        let mut previous = Events::with_capacity(1);
        let limit = Some(Duration::from_secs(1));
        poll.poll(&mut previous, limit).unwrap();
        let stale = previous
            .iter()
            .next()
            .expect("readiness queued before retirement");

        regs.borrow_mut().remove(0);
        Scope::new(1, &regs)
            .put_fd(fd, FdFlags::READ, false)
            .unwrap();
        assert!(regs.borrow_mut().ready(stale).is_none());
        let mut current = Events::with_capacity(1);
        poll.poll(&mut current, limit).unwrap();
        let ready = current.iter().next().expect("reused fd is still readable");
        assert_eq!(regs.borrow_mut().ready(ready), Some((1, fd, FdFlags::READ)));
    }
}
