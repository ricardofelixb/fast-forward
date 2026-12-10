//! Owns the HID connection for a live Komplete Kontrol keyboard.

use std::{
    collections::VecDeque,
    io::{self, ErrorKind},
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use ff_core::{Command, GestureId, Project, Track, TrackKind};
use ff_kontrol::{
    Decoder, Event, Leds, discovery, host_mode, midi_mode, models::Model, report, screen::Frame,
};
use mio::{Events, Interest, Poll, Registry, Token, Waker, unix::SourceFd};
use serde::{Deserialize, Serialize};

use crate::{SessionHandle, session::Snapshot};

mod bindings;
mod clap_worker;
mod device;
mod display;
mod knobs;
mod presets;
mod tap;
mod ui;

use bindings::Bindings;
pub use device::Device;
use display::Display;
pub use knobs::{Knob, KnobMap};
pub use tap::TapTempo;
pub use ui::{UiKey, UiLink, UiRequest};

const DISCOVERY: Duration = Duration::from_secs(1);
// The shortest half-beat is 75 ms at 400 BPM, faster than the screen refresh.
const COUNT_IN_LED_REFRESH: Duration = Duration::from_millis(25);
const DEVICE: Token = Token(0);
const STOP: Token = Token(1);

fn note_tracks(project: &Project) -> impl DoubleEndedIterator<Item = &Track> {
    project
        .tracks()
        .iter()
        .filter(|track| track.kind() == TrackKind::Notes)
        .map(AsRef::as_ref)
}

fn selected_track(view: &Snapshot) -> Option<&Track> {
    view.status
        .armed
        .as_deref()
        .and_then(|id| view.project.note_track(id).ok())
}

fn next_gesture() -> GestureId {
    // A reconnect must not join the last gesture from the old connection.
    static NEXT: AtomicU64 = AtomicU64::new(1);
    GestureId(NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Whether a live session can drive a keyboard.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ControllerState {
    /// This session is not running the controller.
    #[default]
    Disabled,
    /// No supported keyboard is available.
    Absent,
    /// The device node cannot be opened with the current permissions.
    NoAccess,
    /// Another session already owns the keyboard.
    Busy,
    /// The session is driving the keyboard over HID.
    Connected,
}

/// Live keyboard status, independent of the MIDI ports that carry notes.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ControllerStatus {
    /// Current connection state.
    pub state: ControllerState,
    /// Short keyboard model name, if found.
    pub model: Option<String>,
    /// Whether this model has been checked on hardware, if found.
    pub verified: Option<bool>,
    /// How to resolve a permissions problem, when applicable.
    pub hint: Option<String>,
}

impl ControllerStatus {
    fn new(state: ControllerState, model: Option<Model>) -> Self {
        Self {
            state,
            model: model.map(|model| model.name().into()),
            verified: model.map(Model::verified),
            hint: (state == ControllerState::NoAccess)
                .then(|| "Run fast-forward controller setup once.".into()),
        }
    }
}

/// Where to discover and open device nodes.
#[derive(Clone, Debug)]
pub struct ControllerOptions {
    /// Sysfs root containing `class/hidraw`.
    pub sys_root: PathBuf,
    /// Device root containing the corresponding `hidraw` nodes.
    pub dev_root: PathBuf,
}

impl Default for ControllerOptions {
    fn default() -> Self {
        Self {
            sys_root: "/sys".into(),
            dev_root: "/dev".into(),
        }
    }
}

/// Owns the controller thread. Dropping it restores MIDI mode and joins the thread.
#[derive(Debug)]
pub struct Controller {
    worker: Option<(Waker, JoinHandle<()>)>,
    initial_status: ControllerStatus,
    ui: UiLink,
}

impl Controller {
    /// Discover and drive the first supported keyboard. Waits for the initial status.
    pub fn start(session: SessionHandle, options: ControllerOptions) -> Self {
        Self::spawn(session, move |registry, session, bindings| {
            let Some(found) = discovery::find(&options.sys_root, &options.dev_root)
                .into_iter()
                .next()
            else {
                session.set_controller(ControllerStatus::new(ControllerState::Absent, None));
                return None;
            };
            let connected = device::open(&found.node).and_then(|file| {
                Connected::start(registry, session, bindings, found.model, Box::new(file))
                    .map_err(|_error| ControllerState::Absent)
            });
            if connected.is_ok() {
                drop(
                    session.execute(
                        Command::MidiConnect {
                            port: found.product,
                        }
                        .into(),
                    ),
                );
            }
            publish(session, found.model, connected)
        })
    }

    /// Drive an already open device without discovery or opening MIDI ports.
    pub fn start_with_device(
        session: SessionHandle,
        model: Model,
        device: impl Device + 'static,
    ) -> Self {
        let mut device: Option<Box<dyn Device>> = Some(Box::new(device));
        Self::spawn(session, move |registry, session, bindings| {
            let device = device.take()?;
            let connected = Connected::start(registry, session, bindings, model, device)
                .map_err(|_error| ControllerState::Absent);
            publish(session, model, connected)
        })
    }

    /// Result of the first discovery attempt, even if the keyboard state has since changed.
    pub fn initial_status(&self) -> &ControllerStatus {
        &self.initial_status
    }

    /// Get the connection used to attach the live window.
    pub fn link(&self) -> UiLink {
        self.ui.clone()
    }

    fn spawn(
        session: SessionHandle,
        discover: impl FnMut(&Registry, &SessionHandle, &mut Bindings) -> Option<Connected>
        + Send
        + 'static,
    ) -> Self {
        let absent = ControllerStatus::new(ControllerState::Absent, None);
        session.set_controller(absent.clone());
        let (started, ready) = mpsc::sync_channel(0);
        let ui = UiLink::default();
        let worker_ui = ui.clone();
        let worker = (|| {
            let poll = Poll::new()?;
            let waker = Waker::new(poll.registry(), STOP)?;
            let thread = thread::Builder::new()
                .name("ff-controller".into())
                .spawn(move || run(poll, &session, discover, started, worker_ui))?;
            Ok::<_, io::Error>((waker, thread))
        })()
        .ok();
        let initial_status = ready.recv().unwrap_or(absent);
        Self {
            worker,
            initial_status,
            ui,
        }
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        if let Some((waker, thread)) = self.worker.take() {
            drop(waker.wake());
            drop(thread.join());
        }
    }
}

fn publish(
    session: &SessionHandle,
    model: Model,
    connected: Result<Connected, ControllerState>,
) -> Option<Connected> {
    let state = connected
        .as_ref()
        .map_or_else(|&state| state, |_| ControllerState::Connected);
    session.set_controller(ControllerStatus::new(state, Some(model)));
    connected.ok()
}

fn run(
    mut poll: Poll,
    session: &SessionHandle,
    mut discover: impl FnMut(&Registry, &SessionHandle, &mut Bindings) -> Option<Connected>,
    started: SyncSender<ControllerStatus>,
    ui: UiLink,
) {
    let mut bindings = Bindings::new(ui);
    let mut active = discover(poll.registry(), session, &mut bindings);
    let mut next_discovery = Instant::now() + DISCOVERY;
    drop(started.send(session.controller_status()));
    drop(started);

    let mut events = Events::with_capacity(2);
    loop {
        bindings.poll_clap();
        let deadline = active.as_ref().map_or(next_discovery, Connected::deadline);
        if let Err(error) = poll.poll(
            &mut events,
            Some(deadline.saturating_duration_since(Instant::now())),
        ) {
            if error.kind() == ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        if events.iter().any(|event| event.token() == STOP) {
            break;
        }
        if let Some(device) = &mut active {
            if device
                .step(poll.registry(), session, &mut bindings, &events)
                .is_err()
            {
                drop(
                    poll.registry()
                        .deregister(&mut SourceFd(&device.io.as_raw_fd())),
                );
                active = None;
                bindings.reset_connection();
                session.set_controller(ControllerStatus::new(ControllerState::Absent, None));
                next_discovery = Instant::now() + DISCOVERY;
            }
        } else if Instant::now() >= next_discovery {
            active = discover(poll.registry(), session, &mut bindings);
            next_discovery = Instant::now() + DISCOVERY;
        }
    }
    if let Some(mut device) = active {
        restore(&mut *device.io, device.model);
    }
    session.set_controller(ControllerStatus::default());
}

struct Connected {
    io: Box<dyn Device>,
    model: Model,
    decoder: Decoder,
    pending: VecDeque<(Event, Instant)>,
    leds: Leds,
    count_in_refresh: Option<Instant>,
    display: Display,
}

impl Connected {
    fn start(
        registry: &Registry,
        session: &SessionHandle,
        bindings: &mut Bindings,
        model: Model,
        mut io: Box<dyn Device>,
    ) -> io::Result<Self> {
        registry.register(&mut SourceFd(&io.as_raw_fd()), DEVICE, Interest::READABLE)?;
        io.write_report(&host_mode())?;
        let view = session.view();
        let leds = bindings.leds(&view, false);
        let display = io.write_report(&report(model, &leds)).and_then(|()| {
            Display::start(
                bindings.knob_frame(session, &view, Instant::now()),
                model,
                &mut *io,
            )
        });
        let display = display.inspect_err(|_| restore(&mut *io, model))?;
        Ok(Self {
            io,
            model,
            decoder: Decoder::new(model),
            pending: VecDeque::new(),
            leds,
            count_in_refresh: view.counting_in().then_some(Instant::now()),
            display,
        })
    }

    fn deadline(&self) -> Instant {
        let display = self.display.deadline();
        self.count_in_refresh
            .map_or(display, |led| led.min(display))
    }

    fn step(
        &mut self,
        registry: &Registry,
        session: &SessionHandle,
        bindings: &mut Bindings,
        events: &Events,
    ) -> io::Result<()> {
        for event in events.iter().filter(|event| event.token() == DEVICE) {
            if event.is_error() || event.is_read_closed() {
                return Err(ErrorKind::NotConnected.into());
            }
            if event.is_readable() {
                self.read(registry)?;
            }
        }
        let buttons_changed = self.dispatch(session, bindings)?;
        let now = Instant::now();
        let refresh = now >= self.display.deadline();
        if buttons_changed || now >= self.deadline() {
            let view = session.view();
            self.update_leds(bindings, &view, now)?;
            self.count_in_refresh = view.counting_in().then_some(now + COUNT_IN_LED_REFRESH);
            if refresh {
                let knob_page =
                    (!bindings.knobs_midi()).then(|| bindings.knob_frame(session, &view, now));
                if knob_page.is_some() {
                    bindings.show_knob_message(&mut self.display);
                }
                self.display
                    .update(&view, now, knob_page, self.model, &mut *self.io)?;
            }
        }
        Ok(())
    }

    fn update_leds(
        &mut self,
        bindings: &Bindings,
        view: &Snapshot,
        now: Instant,
    ) -> io::Result<()> {
        let leds = bindings.leds(view, self.display.showing_tracks(now));
        if leds != self.leds {
            self.io.write_report(&report(self.model, &leds))?;
            self.leds = leds;
        }
        Ok(())
    }

    fn dispatch(&mut self, session: &SessionHandle, bindings: &mut Bindings) -> io::Result<bool> {
        let mut buttons_changed = false;
        // Owner commands such as Undo cannot overtake the final detents of a gesture.
        while let Some(&(event, now)) = self.pending.front() {
            if bindings.waits_for_clap(event) {
                break;
            }
            self.pending.pop_front();
            buttons_changed |= matches!(event, Event::Pressed(_) | Event::Released(_));
            let was_midi = bindings.knobs_midi();
            bindings.handle(event, now, session, &mut self.display);
            let midi = bindings.knobs_midi();
            if midi != was_midi {
                self.io
                    .write_report(&if midi { midi_mode() } else { host_mode() })?;
            }
        }
        Ok(buttons_changed)
    }

    fn read(&mut self, registry: &Registry) -> io::Result<()> {
        let mut input = [0; 64];
        match self.io.read_report(&mut input) {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(length) => {
                let now = Instant::now();
                let mut events = Vec::new();
                self.decoder.feed(&input[..length], &mut events);
                self.pending
                    .extend(events.into_iter().map(|event| (event, now)));
            }
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
            Err(error) => return Err(error),
        }
        // Mio uses edge-triggered readiness. Rearm after one report so a second
        // queued report can wake us even if the device never stopped being readable.
        registry.reregister(
            &mut SourceFd(&self.io.as_raw_fd()),
            DEVICE,
            Interest::READABLE,
        )
    }
}

fn restore(device: &mut dyn Device, model: Model) {
    drop(device.write_report(&midi_mode()));
    drop(device.write_report(&report(model, &Leds::default())));
    drop(display::write(device, model, &Frame::default()));
}
