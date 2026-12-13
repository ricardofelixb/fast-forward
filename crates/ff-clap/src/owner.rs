use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::CString,
    io,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError, atomic::Ordering, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use clack_extensions::{latency::PluginLatency, note_ports::NoteDialects};
use clack_host::prelude::PluginAudioConfiguration;
use mio::{Events, Poll, Waker};
use rtrb::{Consumer, RingBuffer};

pub(crate) mod editor;
mod events;
mod restart;
pub(crate) use events::Scope;
use events::{IDLE, Registrations, WAKE};
use restart::Active;
pub(crate) use restart::{AudioRestart, Stopped};

use crate::{
    BLOCK_FRAMES, Catalog, ClapError, Descriptor, Edit, Edited, Entry, Instance, LiveEdit,
    OfflineInstrument, Param, StateHandle,
    host::Signals,
    offline::{AudioProcessor, BlockResult, Buffers, Processing, RenderBlock, RetiringAudio},
    params::{AUTOMATION_EVENTS, PARAM_QUEUE, ParamChange},
};

static OWNER: Mutex<Owner> = Mutex::new(Owner::Idle);

#[derive(Clone, Copy)]
pub(crate) enum Role {
    Instrument,
    Effect,
}

#[derive(Clone, PartialEq, Eq)]
enum Layout {
    Instrument(NoteDialects),
    Effect([Vec<usize>; 2]),
}

pub(crate) enum Ports {
    Instrument(NoteDialects, Consumer<ParamChange>),
    Effect([Vec<usize>; 2], u32, Consumer<ParamChange>),
}

type Prepared = (u64, Option<Processing>, Ports, Arc<Signals>);
type Rendered = (Buffers, Result<BlockResult, ClapError>);
type Activated = (Active, Stopped, Layout, AudioRestart);
type Reply<T> = mpsc::SyncSender<Result<T, ClapError>>;
type CatalogQuery = Box<dyn FnOnce(&Catalog) + Send>;

pub(crate) enum Message {
    Catalog(CatalogQuery),
    Prepare(Role, String, Option<Arc<[u8]>>, u32, bool, Reply<Prepared>),
    Render(u64, RenderBlock, Reply<Rendered>),
    StopOffline(u64, Reply<()>),
    QueueParam(u64, ParamChange, Reply<bool>),
    EditLiveParam(u64, Edit, Reply<LiveEdit>),
    Save(u64, Reply<Option<Arc<[u8]>>>),
    Load(u64, Arc<[u8]>, Reply<u64>),
    Params(u64, Reply<Vec<Param>>),
    Latency(u64, Reply<u32>),
    DescribeState(String, Option<Vec<u8>>, Reply<Vec<Param>>),
    EditState(String, Option<Vec<u8>>, Edit, Reply<Edited>),
    Show(
        u64,
        Option<mpsc::SyncSender<()>>,
        mpsc::SyncSender<Result<(), editor::EditorError>>,
    ),
    Dispose(u64, Option<RetiringAudio>, mpsc::SyncSender<()>),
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
    pub(crate) fn send(&self, message: Message) -> io::Result<()> {
        self.send.send(message).map_err(|_disconnected| closed())?;
        // This mailbox is control-only. Audio-role requests use atomics instead.
        while let Err(err) = self.wake.wake() {
            if err.kind() != io::ErrorKind::Interrupted {
                break;
            }
        }
        Ok(())
    }

    pub(crate) fn request<T>(
        &self,
        message: impl FnOnce(Reply<T>) -> Message,
    ) -> Result<T, ClapError> {
        let (reply, result) = mpsc::sync_channel(0);
        self.send(message(reply)).map_err(ClapError::Owner)?;
        result
            .recv()
            .map_err(|_disconnected| ClapError::Owner(closed()))?
    }
}

/// Lists the installed instrument descriptors on the process's CLAP owner.
/// The first call scans trusted search roots and keeps their catalog until shutdown.
///
/// # Errors
/// Returns an error if the owner cannot start or has stopped.
pub fn installed_instruments() -> io::Result<Vec<Descriptor>> {
    let mut plugins = installed_plugins()?;
    plugins.retain(Descriptor::is_instrument);
    Ok(plugins)
}

/// Lists installed instruments and effects by ID on the process's CLAP owner.
/// The first call scans trusted search roots and keeps their catalog until shutdown.
///
/// # Errors
/// Returns an error if the owner cannot start or has stopped.
pub fn installed_plugins() -> io::Result<Vec<Descriptor>> {
    let (reply, result) = mpsc::channel();
    owner()?.send(Message::Catalog(Box::new(move |catalog| {
        let _sent = reply.send(catalog.plugins().cloned().collect());
    })))?;
    result.recv().map_err(|_disconnected| closed())
}

pub(super) fn preset_bundle(id: &str) -> Result<Option<PathBuf>, ClapError> {
    let id = id.to_owned();
    owner().map_err(ClapError::Owner)?.request(|reply| {
        Message::Catalog(Box::new(move |catalog| {
            let bundle = catalog
                .entry(&id)
                .ok_or(ClapError::MissingDescriptor(id))
                .map(Entry::preset_bundle);
            let _sent = reply.send(bundle);
        }))
    })
}

/// Checks whether a fresh, inactive instance exposes preset loading.
///
/// # Errors
/// Returns an error if the plugin cannot be opened or lacks `clap.preset-load`.
pub fn require_preset_load(id: &str) -> Result<(), ClapError> {
    let id = id.to_owned();
    owner().map_err(ClapError::Owner)?.request(|reply| {
        Message::Catalog(Box::new(move |catalog| {
            let result = load_inactive(catalog, &id, None)
                .and_then(|mut instance| instance.preset_loader().map(|_| ()));
            let _sent = reply.send(result);
        }))
    })
}

/// Reads parameters from a fresh, inactive instrument or effect, optionally restoring saved state.
///
/// # Errors
/// Returns an error if the descriptor cannot be opened, the state is rejected, or
/// the plugin has no parameter extension.
pub fn describe_state(id: &str, state: Option<&[u8]>) -> Result<Vec<Param>, ClapError> {
    owner()
        .map_err(ClapError::Owner)?
        .request(|reply| Message::DescribeState(id.to_owned(), state.map(<[u8]>::to_vec), reply))
}

/// Applies an edit to a fresh, inactive instrument or effect and saves its state.
///
/// # Errors
/// Returns an error if the plugin cannot be opened or restored, the edit is
/// invalid, or the plugin cannot save state.
pub fn edit_state(id: &str, state: Option<&[u8]>, edit: Edit) -> Result<Edited, ClapError> {
    owner()
        .map_err(ClapError::Owner)?
        .request(|reply| Message::EditState(id.to_owned(), state.map(<[u8]>::to_vec), edit, reply))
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
    prepare_note_processor(id, state, rate, true, 0)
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
    prepare_note_processor(id, state, rate, false, events)
}

fn prepare_note_processor(
    id: &str,
    state: Option<Arc<[u8]>>,
    rate: u32,
    offline: bool,
    events: usize,
) -> Result<OfflineInstrument, ClapError> {
    let capacity = events
        .checked_add(PARAM_QUEUE + AUTOMATION_EVENTS)
        .ok_or(ClapError::RenderSettings)?;
    let (audio, Ports::Instrument(dialect, params)) =
        prepare(Role::Instrument, id, state, rate, offline, capacity)?
    else {
        unreachable!("the owner validated an instrument")
    };
    Ok(OfflineInstrument::new(audio, dialect, rate, events, params))
}

pub(crate) fn prepare(
    role: Role,
    id: &str,
    state: Option<Arc<[u8]>>,
    rate: u32,
    offline: bool,
    events: usize,
) -> Result<(AudioProcessor, Ports), ClapError> {
    let owner = owner().map_err(ClapError::Owner)?;
    let (token, live, ports, signals) = owner
        .request(|reply| Message::Prepare(role, id.to_owned(), state, rate, offline, reply))?;
    let (input, output): (&[usize], &[usize]) = match &ports {
        Ports::Instrument(..) => (&[], &[2]),
        Ports::Effect([input, output], ..) => (input, output),
    };
    let audio = AudioProcessor::new(
        StateHandle {
            token,
            owner,
            signals,
        },
        live,
        events,
        input,
        output,
    );
    Ok((audio, ports))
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
            Some(Message::Catalog(query)) if !closing => query(&catalog),
            Some(Message::Prepare(role, id, state, rate, offline, reply)) if !closing => {
                let token = generation;
                generation = generation
                    .checked_add(1)
                    .expect("instance generations cannot wrap");
                let scope = Scope::new(token, &registrations);
                let result = activate(&catalog, role, &id, state.as_deref(), rate, offline, scope);
                finish_prepare(result, &reply, token, &registrations, &mut active);
            }
            Some(Message::Render(token, block, reply)) => {
                Active::render_offline(active.get_mut(&token), block, &reply);
            }
            Some(Message::StopOffline(token, reply)) => {
                Active::stop_offline(active.get_mut(&token), &reply);
            }
            Some(Message::QueueParam(token, change, reply)) => {
                let queued = active
                    .get_mut(&token)
                    .is_some_and(|active| active.queue_param(change));
                let _sent = reply.send(Ok(queued));
            }
            Some(Message::EditLiveParam(token, edit, reply)) => {
                Active::request_edit(active.get_mut(&token), edit, reply);
            }
            Some(Message::Save(token, reply)) => {
                let snapshot = active
                    .get_mut(&token)
                    .ok_or(ClapError::StateSave("instance has retired"))
                    .and_then(|active| active.instance.save_state())
                    .map(|bytes| bytes.map(Arc::from));
                let _sent = reply.send(snapshot);
            }
            Some(Message::Load(token, bytes, reply)) => {
                let _sent = reply.send(load_live_state(active.get_mut(&token), &bytes));
            }
            Some(Message::Params(token, reply)) => {
                let _sent = reply.send(instance(&mut active, token).and_then(Instance::params));
            }
            Some(Message::Latency(token, reply)) => {
                let _sent = reply.send(instance(&mut active, token).map(Instance::latency));
            }
            Some(Message::DescribeState(id, state, reply)) if !closing => {
                let _sent = reply.send(
                    load_inactive(&catalog, &id, state.as_deref())
                        .and_then(|mut instance| instance.params()),
                );
            }
            Some(Message::EditState(id, state, edit, reply)) if !closing => {
                let _sent = reply.send(edit_inactive(&catalog, &id, state.as_deref(), edit));
            }
            Some(Message::Show(token, transport, reply)) => {
                let result = active
                    .get_mut(&token)
                    .filter(|_| !closing)
                    .ok_or(editor::EditorError::NoLiveInstance)
                    .and_then(|instance| instance.show_editor(transport));
                let _sent = reply.send(result);
            }
            Some(Message::Dispose(token, audio, done)) => {
                if let Some(instance) = active.remove(&token) {
                    instance.retire(audio);
                    registrations.borrow_mut().remove(token);
                }
                let _done = done.send(());
            }
            Some(Message::Shutdown) => {
                closing = true;
                active.values_mut().for_each(Active::close_editor);
            }
            Some(
                Message::Catalog(_)
                | Message::Prepare(..)
                | Message::DescribeState(..)
                | Message::EditState(..),
            )
            | None => {}
        }
        if closing && active.is_empty() {
            break;
        }
        dispatch_events(&registrations, &ready, &mut active);
        let timeout = poll_timeout(&registrations, had_message, !active.is_empty());
        poll_events(&mut poll, &mut ready, timeout);
    }
}

fn load_live_state(active: Option<&mut Active>, bytes: &[u8]) -> Result<u64, ClapError> {
    let active = active.ok_or(ClapError::StateLoad("instance has retired"))?;
    // A delayed edit must not overwrite a revision loaded since it was queued.
    active.supersede_params();
    active.instance.restore_state(bytes)?;
    let signals = active.instance.signals();
    signals.state_loads.fetch_add(1, Ordering::Release);
    Ok(signals.generation.load(Ordering::Acquire))
}

fn poll_events(poll: &mut Poll, ready: &mut Events, timeout: Option<Duration>) {
    if let Err(err) = poll.poll(ready, timeout) {
        ready.clear();
        if err.kind() != io::ErrorKind::Interrupted {
            thread::sleep(IDLE);
        }
    }
}

fn poll_timeout(
    registrations: &RefCell<Registrations>,
    had_message: bool,
    active: bool,
) -> Option<Duration> {
    let now = Instant::now();
    let deadline = registrations.borrow_mut().deadline(now);
    if had_message {
        Some(Duration::ZERO)
    } else if active {
        Some(deadline.map_or(IDLE, |due| due.saturating_duration_since(now).min(IDLE)))
    } else {
        None
    }
}

fn finish_prepare(
    result: Result<Activated, ClapError>,
    reply: &Reply<Prepared>,
    token: u64,
    registrations: &RefCell<Registrations>,
    active: &mut BTreeMap<u64, Active>,
) {
    let (mut instance, processor, layout, restart) = match result {
        Ok(prepared) => prepared,
        Err(err) => {
            registrations.borrow_mut().remove(token);
            let _sent = reply.send(Err(err));
            return;
        }
    };
    let (send, receive) = RingBuffer::new(PARAM_QUEUE);
    instance.params = Some(send);
    let ports = match layout {
        Layout::Instrument(dialect) => Ports::Instrument(dialect, receive),
        Layout::Effect(layout) => Ports::Effect(layout, instance.instance.latency(), receive),
    };
    let signals = instance.instance.signals();
    let mut audio = Processing::new(processor, restart);
    let live = if instance.offline {
        if let Err(error) = audio.start() {
            instance.retire(Some(audio.retire()));
            registrations.borrow_mut().remove(token);
            let _sent = reply.send(Err(error));
            return;
        }
        instance.offline_audio = Some(audio);
        None
    } else {
        Some(audio)
    };
    match reply.send(Ok((token, live, ports, signals))) {
        Ok(()) => {
            active.insert(token, instance);
        }
        Err(mpsc::SendError(Ok((_, live, _, _)))) => {
            instance.retire(live.map(Processing::retire));
            registrations.borrow_mut().remove(token);
        }
        Err(mpsc::SendError(Err(_))) => unreachable!("sent a successful activation"),
    }
}

impl Instance {
    fn latency(&mut self) -> u32 {
        let plugin = self.0.plugin_handle();
        plugin
            .get_extension::<PluginLatency>()
            .map_or(0, |latency| latency.get(&plugin))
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

fn load(
    entry: Option<&Entry>,
    id: &str,
    state: Option<&[u8]>,
    scope: Option<Scope>,
) -> Result<Instance, ClapError> {
    let missing = || ClapError::MissingDescriptor(id.to_owned());
    let entry = entry.ok_or_else(missing)?;
    let id = CString::new(id).map_err(|_nul| missing())?;
    let mut instance = entry.instantiate_with_events(&id, scope)?;
    if let Some(bytes) = state {
        instance.restore_state(bytes)?;
    }
    Ok(instance)
}

fn load_inactive(catalog: &Catalog, id: &str, state: Option<&[u8]>) -> Result<Instance, ClapError> {
    let entry = catalog.instrument(id).or_else(|| catalog.effect(id));
    let mut instance = load(entry, id, state, None)?;
    instance.dispatch_callback();
    Ok(instance)
}

fn edit_inactive(
    catalog: &Catalog,
    id: &str,
    state: Option<&[u8]>,
    edit: Edit,
) -> Result<Edited, ClapError> {
    let mut instance = load_inactive(catalog, id, state)?;
    let params = match edit {
        Edit::Preset { location, load_key } => {
            instance.load_preset(&location, load_key.as_deref())?;
            None
        }
        param => Some(instance.edit_param(param)?),
    };
    let bytes = instance
        .save_state()?
        .ok_or(ClapError::StateSave("plugin has no state extension"))?;
    Ok(Edited { bytes, params })
}

fn activate(
    catalog: &Catalog,
    role: Role,
    id: &str,
    state: Option<&[u8]>,
    rate: u32,
    offline: bool,
    scope: Scope,
) -> Result<Activated, ClapError> {
    let entry = match role {
        Role::Instrument => catalog.instrument(id),
        Role::Effect => catalog.effect(id),
    };
    let mut instance = load(entry, id, state, Some(scope))?;
    let layout = match role {
        Role::Instrument => Layout::Instrument(instance.instrument_dialect()?),
        Role::Effect => Layout::Effect(instance.effect_layout()?),
    };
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
    let (active, restart) = Active::new(instance, config, layout.clone(), offline);
    Ok((active, processor, layout, restart))
}

fn instance(active: &mut BTreeMap<u64, Active>, token: u64) -> Result<&mut Instance, ClapError> {
    active
        .get_mut(&token)
        .map(|active| &mut active.instance)
        .ok_or_else(retired)
}

fn retired() -> ClapError {
    ClapError::Owner(io::Error::other("instance has retired"))
}

fn closed() -> io::Error {
    io::Error::other("the CLAP owner has stopped")
}

/// Stops accepting work and waits for other workers to release active plugins.
/// Drop any processors held by the calling thread before calling this.
pub fn shutdown() {
    let mut state = OWNER.lock().unwrap_or_else(PoisonError::into_inner);
    if let Owner::Running(send, worker) = std::mem::replace(&mut *state, Owner::Closed) {
        drop(state);
        let _sent = send.send(Message::Shutdown);
        drop(worker.join());
    }
}
