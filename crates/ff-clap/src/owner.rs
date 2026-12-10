use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::CString,
    io,
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use clack_extensions::note_ports::NoteDialects;
use clack_host::prelude::PluginAudioConfiguration;
use mio::{Events, Poll, Waker};

pub(crate) mod editor;
mod events;
mod restart;
pub(crate) use events::Scope;
use events::{IDLE, Registrations, WAKE};
use restart::Active;
pub(crate) use restart::{AudioRestart, Stopped};

use crate::{BLOCK_FRAMES, Catalog, ClapError, Descriptor, OfflineInstrument, host::Signals};

static OWNER: Mutex<Owner> = Mutex::new(Owner::Idle);

type Prepared = (u64, Stopped, NoteDialects, Arc<Signals>, AudioRestart);
type StateReply = mpsc::SyncSender<Result<Option<Arc<[u8]>>, ClapError>>;

pub(crate) enum Message {
    List(mpsc::Sender<Vec<Descriptor>>),
    Prepare(
        String,
        Option<Arc<[u8]>>,
        u32,
        bool,
        mpsc::SyncSender<Result<Prepared, ClapError>>,
    ),
    Save(u64, StateReply),
    Show(u64, mpsc::SyncSender<Result<(), editor::EditorError>>),
    Dispose(u64, Option<Stopped>, AudioRestart, mpsc::SyncSender<()>),
    Shutdown,
}

enum Owner {
    Idle,
    Running(Mailbox, JoinHandle<()>),
    Closed,
}

#[derive(Clone, Debug)]
pub(crate) struct Mailbox {
    send: mpsc::Sender<Message>,
    wake: Arc<Waker>,
}

impl Mailbox {
    pub(crate) fn send(&self, message: Message) -> Result<(), mpsc::SendError<Message>> {
        self.send.send(message)?;
        // This mailbox is control-only. Audio-role requests use atomics instead.
        while let Err(err) = self.wake.wake() {
            if err.kind() != io::ErrorKind::Interrupted {
                break;
            }
        }
        Ok(())
    }
}

/// Lists the installed instrument descriptors on the process's CLAP owner.
/// The first call scans trusted search roots and keeps their catalog until shutdown.
///
/// # Errors
/// Returns an error if the owner cannot start or has stopped.
pub fn installed_instruments() -> io::Result<Vec<Descriptor>> {
    let (reply, result) = mpsc::channel();
    owner()?
        .send(Message::List(reply))
        .map_err(|_disconnected| closed())?;
    result.recv().map_err(|_disconnected| closed())
}

/// Creates a new headless instrument for this render from a trusted installed descriptor.
///
/// # Errors
/// Returns an error if the instrument cannot be resolved, initialized or started offline.
pub fn prepare_instrument(id: &str, rate: u32) -> Result<OfflineInstrument, ClapError> {
    prepare_instrument_with_state(id, None, rate)
}

/// Creates a fresh offline instrument, restoring saved state before activation.
///
/// # Errors
/// Returns an error if the state is rejected or the instrument cannot start offline.
pub fn prepare_instrument_with_state(
    id: &str,
    state: Option<Arc<[u8]>>,
    rate: u32,
) -> Result<OfflineInstrument, ClapError> {
    let mut instrument = prepare(id, state, rate, true, 0)?;
    instrument.start()?;
    Ok(instrument)
}

/// Activates a live instrument and allocates its buffers without starting processing.
///
/// # Errors
/// Returns an error if the instrument cannot be resolved, initialized or activated.
pub fn prepare_live_instrument(
    id: &str,
    rate: u32,
    events: usize,
    state: Option<Arc<[u8]>>,
) -> Result<OfflineInstrument, ClapError> {
    prepare(id, state, rate, false, events)
}

fn prepare(
    id: &str,
    state: Option<Arc<[u8]>>,
    rate: u32,
    offline: bool,
    events: usize,
) -> Result<OfflineInstrument, ClapError> {
    let owner = owner().map_err(ClapError::Owner)?;
    let (reply, result) = mpsc::sync_channel(0);
    owner
        .send(Message::Prepare(id.to_owned(), state, rate, offline, reply))
        .map_err(|_disconnected| ClapError::Owner(closed()))?;
    let (token, processor, dialect, signals, restart) = result
        .recv()
        .map_err(|_disconnected| ClapError::Owner(closed()))??;
    Ok(OfflineInstrument::new(
        crate::StateHandle {
            token,
            owner,
            signals,
        },
        processor,
        restart,
        dialect,
        rate,
        events,
    ))
}

fn owner() -> io::Result<Mailbox> {
    let mut owner = OWNER.lock().unwrap_or_else(PoisonError::into_inner);
    if matches!(*owner, Owner::Idle) {
        let (send, receive) = mpsc::channel();
        let poll = Poll::new()?;
        let registry = poll.registry().try_clone()?;
        let wake = Arc::new(Waker::new(poll.registry(), WAKE)?);
        let worker = thread::Builder::new()
            .name("ff-clap".into())
            .spawn(move || serve(&receive, poll, registry))?;
        *owner = Owner::Running(Mailbox { send, wake }, worker);
    }
    match &*owner {
        Owner::Running(send, _) => Ok(send.clone()),
        Owner::Idle | Owner::Closed => Err(closed()),
    }
}

fn serve(receive: &mpsc::Receiver<Message>, mut poll: Poll, registry: mio::Registry) {
    let catalog = Catalog::installed();
    let registrations = Registrations::new(registry);
    let mut ready = Events::with_capacity(64);
    let mut active = BTreeMap::<u64, Active>::new();
    let mut generation = 0_u64;
    let mut closing = false;
    loop {
        // Take one command per turn so neither a command flood nor a busy fd
        // can starve the timers. Apply retirement before dispatching old readiness.
        let message = match receive.try_recv() {
            Ok(message) => Some(message),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => break,
        };
        let had_message = message.is_some();
        match message {
            Some(Message::List(reply)) if !closing => {
                let _sent = reply.send(catalog.instruments().cloned().collect());
            }
            Some(Message::Prepare(id, state, rate, offline, reply)) if !closing => {
                let token = generation;
                generation = generation
                    .checked_add(1)
                    .expect("instance generations cannot wrap");
                let scope = Scope::new(token, &registrations);
                match activate(&catalog, &id, state.as_deref(), rate, offline, scope) {
                    Ok((instance, processor, dialect, restart)) => {
                        let signals = instance.instance.signals();
                        match reply.send(Ok((token, processor, dialect, signals, restart))) {
                            Ok(()) => {
                                active.insert(token, instance);
                            }
                            Err(mpsc::SendError(Ok((_, processor, _, _, restart)))) => {
                                instance.retire(Some(processor), restart);
                                registrations.borrow_mut().remove(token);
                            }
                            Err(mpsc::SendError(Err(_))) => {
                                unreachable!("sent a successful activation")
                            }
                        }
                    }
                    Err(err) => {
                        registrations.borrow_mut().remove(token);
                        let _sent = reply.send(Err(err));
                    }
                }
            }
            Some(Message::Save(token, reply)) => {
                let snapshot = active
                    .get_mut(&token)
                    .ok_or(ClapError::StateSave("instance has retired"))
                    .and_then(|active| active.instance.save_state());
                let _sent = reply.send(snapshot);
            }
            Some(Message::Show(token, reply)) => {
                let result = active
                    .get_mut(&token)
                    .filter(|_| !closing)
                    .ok_or(editor::EditorError::NoLiveInstance)
                    .and_then(Active::show_editor);
                let _sent = reply.send(result);
            }
            Some(Message::Dispose(token, processor, restart, done)) => {
                if let Some(instance) = active.remove(&token) {
                    instance.retire(processor, restart);
                    registrations.borrow_mut().remove(token);
                }
                let _done = done.send(());
            }
            Some(Message::Shutdown) => {
                closing = true;
                for instance in active.values_mut() {
                    instance.close_editor();
                }
            }
            Some(Message::List(_) | Message::Prepare(..)) | None => {}
        }
        if closing && active.is_empty() {
            break;
        }
        dispatch_events(&registrations, &ready, &mut active);
        let now = Instant::now();
        let deadline = registrations.borrow_mut().deadline(now);
        let timeout = if had_message {
            Some(Duration::ZERO)
        } else if active.is_empty() {
            None
        } else {
            Some(deadline.map_or(IDLE, |due| due.saturating_duration_since(now).min(IDLE)))
        };
        if let Err(err) = poll.poll(&mut ready, timeout) {
            ready.clear();
            if err.kind() != io::ErrorKind::Interrupted {
                thread::sleep(IDLE);
            }
        }
    }
}

fn dispatch_events(
    registrations: &RefCell<Registrations>,
    ready: &Events,
    active: &mut BTreeMap<u64, Active>,
) {
    for event in ready {
        let fired = registrations.borrow_mut().ready(event);
        if let Some((token, fd, flags)) = fired
            && let Some(instance) = active.get_mut(&token)
        {
            instance.instance.on_fd(fd, flags);
        }
    }
    let now = Instant::now();
    let due = registrations.borrow().due(now);
    for (token, id) in due {
        let registered = registrations.borrow_mut().tick(id, now);
        if registered && let Some(instance) = active.get_mut(&token) {
            instance.instance.on_timer(id);
        }
    }
    for instance in active.values_mut() {
        instance.service();
    }
}

fn activate(
    catalog: &Catalog,
    id: &str,
    state: Option<&[u8]>,
    rate: u32,
    offline: bool,
    scope: Scope,
) -> Result<(Active, Stopped, NoteDialects, AudioRestart), ClapError> {
    let missing = || ClapError::MissingDescriptor(id.to_owned());
    let entry = catalog.instrument(id).ok_or_else(missing)?;
    let id = CString::new(id).map_err(|_nul| missing())?;
    let mut instance = entry.instantiate_with_events(&id, Some(scope))?;
    if let Some(bytes) = state {
        instance.restore_state(bytes)?;
    }
    let dialect = instance.instrument_dialect()?;
    if offline {
        instance.offline_mode()?;
    }
    instance.dispatch_callback();
    let config = PluginAudioConfiguration {
        sample_rate: f64::from(rate),
        min_frames_count: 1,
        max_frames_count: u32::try_from(BLOCK_FRAMES)
            .map_err(|_overflow| ClapError::RenderSettings)?,
    };
    let processor = instance.0.activate(|_, _| (), config)?;
    instance.dispatch_callback();
    let (active, restart) = Active::new(instance, config, dialect, offline);
    Ok((active, processor, dialect, restart))
}

fn closed() -> io::Error {
    io::Error::other("the CLAP owner has stopped")
}

/// Stops accepting work and waits for other workers to release active instruments.
/// Drop any instruments held by the calling thread before calling this.
pub fn shutdown() {
    let mut state = OWNER.lock().unwrap_or_else(PoisonError::into_inner);
    if let Owner::Running(send, worker) = std::mem::replace(&mut *state, Owner::Closed) {
        drop(state);
        let _sent = send.send(Message::Shutdown);
        drop(worker.join());
    }
}
