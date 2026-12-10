use std::{
    collections::BTreeMap,
    ffi::CString,
    io,
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread::{self, JoinHandle},
    time::Duration,
};

use clack_extensions::note_ports::NoteDialects;
use clack_host::prelude::{PluginAudioConfiguration, StoppedPluginAudioProcessor};

use crate::{
    BLOCK_FRAMES, Catalog, ClapError, Descriptor, Instance, OfflineInstrument,
    host::{Host, Signals},
};

static OWNER: Mutex<Owner> = Mutex::new(Owner::Idle);

type Prepared = (
    u64,
    StoppedPluginAudioProcessor<Host>,
    NoteDialects,
    Arc<Signals>,
);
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
    Dispose(u64, StoppedPluginAudioProcessor<Host>, mpsc::SyncSender<()>),
    Shutdown,
}

enum Owner {
    Idle,
    Running(mpsc::Sender<Message>, JoinHandle<()>),
    Closed,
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
    let (token, processor, dialect, signals) = result
        .recv()
        .map_err(|_disconnected| ClapError::Owner(closed()))??;
    Ok(OfflineInstrument::new(
        crate::StateHandle {
            token,
            owner,
            signals,
        },
        processor,
        dialect,
        rate,
        events,
    ))
}

fn owner() -> io::Result<mpsc::Sender<Message>> {
    let mut owner = OWNER.lock().unwrap_or_else(PoisonError::into_inner);
    if matches!(*owner, Owner::Idle) {
        let (send, receive) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("ff-clap".into())
            .spawn(move || serve(&receive))?;
        *owner = Owner::Running(send, worker);
    }
    match &*owner {
        Owner::Running(send, _) => Ok(send.clone()),
        Owner::Idle | Owner::Closed => Err(closed()),
    }
}

fn serve(receive: &mpsc::Receiver<Message>) {
    let catalog = Catalog::installed();
    let mut active = BTreeMap::<u64, Instance>::new();
    let mut token = 0;
    let mut closing = false;
    loop {
        let message = if active.is_empty() {
            receive
                .recv()
                .map_err(|_disconnected| mpsc::RecvTimeoutError::Disconnected)
        } else {
            receive.recv_timeout(Duration::from_millis(2))
        };
        for instance in active.values_mut() {
            instance.dispatch_callback();
        }
        let message = match message {
            Ok(message) => message,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        match message {
            Message::List(reply) if !closing => {
                let _sent = reply.send(catalog.instruments().cloned().collect());
            }
            Message::Prepare(id, state, rate, offline, reply) if !closing => {
                match activate(&catalog, &id, state.as_deref(), rate, offline) {
                    Ok((mut instance, processor, dialect)) => {
                        match reply.send(Ok((token, processor, dialect, instance.signals()))) {
                            Ok(()) => {
                                active.insert(token, instance);
                                token += 1;
                            }
                            Err(mpsc::SendError(Ok((_, processor, _, _)))) => {
                                instance.0.deactivate(processor);
                            }
                            Err(mpsc::SendError(Err(_))) => {
                                unreachable!("sent a successful activation")
                            }
                        }
                    }
                    Err(err) => {
                        let _sent = reply.send(Err(err));
                    }
                }
            }
            Message::Save(token, reply) => {
                let snapshot = active
                    .get_mut(&token)
                    .ok_or(ClapError::StateSave("instance has retired"))
                    .and_then(Instance::save_state);
                let _sent = reply.send(snapshot);
            }
            Message::Dispose(token, processor, done) => {
                if let Some(mut instance) = active.remove(&token) {
                    instance.dispatch_callback();
                    instance.0.deactivate(processor);
                    instance.dispatch_callback();
                }
                let _done = done.send(());
            }
            Message::Shutdown => closing = true,
            Message::List(_) | Message::Prepare(..) => {}
        }
        if closing && active.is_empty() {
            break;
        }
    }
}

fn activate(
    catalog: &Catalog,
    id: &str,
    state: Option<&[u8]>,
    rate: u32,
    offline: bool,
) -> Result<(Instance, StoppedPluginAudioProcessor<Host>, NoteDialects), ClapError> {
    let missing = || ClapError::MissingDescriptor(id.to_owned());
    let entry = catalog.instrument(id).ok_or_else(missing)?;
    let id = CString::new(id).map_err(|_nul| missing())?;
    let mut instance = entry.instantiate(&id)?;
    if let Some(bytes) = state {
        instance.restore_state(bytes)?;
    }
    let dialect = instance.instrument_dialect()?;
    if offline {
        instance.offline_mode()?;
    }
    instance.dispatch_callback();
    let processor = instance.0.activate(
        |_, _| (),
        PluginAudioConfiguration {
            sample_rate: f64::from(rate),
            min_frames_count: 1,
            max_frames_count: u32::try_from(BLOCK_FRAMES)
                .map_err(|_overflow| ClapError::RenderSettings)?,
        },
    )?;
    instance.dispatch_callback();
    Ok((instance, processor, dialect))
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
