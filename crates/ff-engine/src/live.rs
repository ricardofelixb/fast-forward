//! The device-independent audio callback and its session-side controls.

use std::{
    collections::VecDeque,
    mem,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use ff_core::Project;
use ff_dsp::{LiveChange, Mixer, Retired, live_changes};
use rtrb::{Consumer, Producer, PushError, RingBuffer};

pub use crate::transport::{Loop, TransportCommand, TransportStatus};
use crate::transport::{Playhead, Transport};

#[derive(Debug)]
enum Message {
    Transport(TransportCommand, u64),
    Reset(Box<State>),
    Tempo(f64),
    Loop(Loop),
    Edit(LiveChange),
}

#[derive(Debug)]
struct State {
    transport: Transport,
    mixer: Mixer,
}

impl State {
    fn new(project: &Project, rate: u32) -> Self {
        Self {
            transport: Transport::new(project, rate),
            mixer: Mixer::live(project, rate),
        }
    }
}

#[derive(Debug)]
enum Returned {
    Edit { _state: Retired },
    Project { _state: Box<State> },
}

/// Owns the mixer and the playback clock on the audio thread.
#[derive(Debug)]
pub struct LiveEngine {
    receive: Consumer<Message>,
    retire: Producer<Returned>,
    playhead: Arc<Playhead>,
    state: State,
    applied: u64,
}

/// Prepares and sends changes from the session thread.
#[derive(Debug)]
pub struct EngineInput {
    send: Producer<Message>,
    retired: Consumer<Returned>,
    pending: VecDeque<Message>,
    sequence: u64,
    rate: u32,
    playhead: Arc<Playhead>,
    project: Project,
}

impl LiveEngine {
    /// Allocates the callback state and its control channel before playback.
    pub fn new(project: &Project, rate: u32) -> (Self, EngineInput) {
        let (send, receive) = RingBuffer::new(128);
        let (retire, retired) = RingBuffer::new(128);
        let playhead = Arc::new(Playhead::default());
        (
            Self {
                receive,
                retire,
                playhead: Arc::clone(&playhead),
                state: State::new(project, rate),
                applied: 0,
            },
            EngineInput {
                send,
                retired,
                pending: VecDeque::new(),
                sequence: 0,
                rate,
                playhead,
                project: project.clone(),
            },
        )
    }

    /// Fills interleaved stereo audio without allocating, freeing, locking or doing IO.
    pub fn process(&mut self, out: &mut [f32]) {
        while !self.retire.is_full() {
            let Some(patch) = self.state.mixer.retired_patch() else {
                break;
            };
            self.retire(Returned::Edit { _state: patch });
        }
        for _ in 0..self.receive.slots() {
            if self.retire.is_full()
                || matches!(self.receive.peek(), Ok(Message::Edit(change)) if !self.state.mixer.ready(change))
            {
                break;
            }
            let Ok(message) = self.receive.pop() else {
                break;
            };
            match message {
                Message::Transport(command, sequence) => {
                    if self.state.transport.command(command) {
                        self.state.mixer.release_live();
                    }
                    self.applied = sequence;
                    self.reposition();
                }
                Message::Reset(mut state) => {
                    mem::swap(&mut self.state, &mut *state);
                    self.retire(Returned::Project { _state: state });
                }
                Message::Tempo(bpm) => {
                    self.state.transport.tempo(bpm);
                    let clock = self.state.transport.clock;
                    self.state.mixer.retime_live(|beat| clock.frame_at(beat));
                }
                Message::Loop(region) => self.state.transport.set_loop(region),
                Message::Edit(change) => {
                    let clock = self.state.transport.clock;
                    if let Some(retired) =
                        self.state.mixer.change(change, |beat| clock.frame_at(beat))
                    {
                        self.retire(Returned::Edit { _state: retired });
                    }
                }
            }
        }
        let (stereo, remainder) = out.as_chunks_mut::<2>();
        for frame in stereo {
            self.wrap();
            if self.state.transport.playing {
                let clock = self.state.transport.clock;
                self.state.mixer.schedule_live(|beat| clock.frame_at(beat));
            }
            self.state.mixer.process(frame);
            self.state.transport.advance();
        }
        remainder.fill(0.0);
        self.wrap();
        self.playhead.publish(&self.state.transport, self.applied);
    }

    fn retire(&mut self, data: Returned) {
        self.retire
            .push(data)
            .expect("only the audio thread fills checked return slots");
    }

    fn reposition(&mut self) {
        let clock = self.state.transport.clock;
        self.state.mixer.position_live(|beat| clock.frame_at(beat));
    }

    fn wrap(&mut self) {
        if self.state.transport.wrap() {
            self.state.mixer.release_live();
            self.reposition();
        }
    }
}

impl EngineInput {
    /// Queues a transport action.
    pub fn transport(&mut self, command: TransportCommand) {
        self.sequence += 1;
        self.push(Message::Transport(command, self.sequence));
    }

    pub(crate) fn wait_for_transport(&mut self) -> bool {
        let deadline = Instant::now() + Duration::from_millis(250);
        while self.playhead.applied() < self.sequence {
            if self.send.is_abandoned() || Instant::now() >= deadline {
                return false;
            }
            self.flush();
            thread::sleep(Duration::from_millis(1));
        }
        true
    }

    pub(crate) fn reset(&mut self, project: &Project) {
        self.push(Message::Reset(Box::new(State::new(project, self.rate))));
        self.project = project.clone();
    }

    /// Queues changes since the previous project snapshot.
    pub fn update(&mut self, project: &Project) {
        if project.tempo().to_bits() != self.project.tempo().to_bits() {
            self.push(Message::Tempo(project.tempo()));
        }
        if project.loop_region() != self.project.loop_region() {
            self.push(Message::Loop(project.loop_region().into()));
        }
        for change in live_changes(&self.project, project, self.rate) {
            self.push(Message::Edit(change));
        }
        self.project = project.clone();
    }

    /// Reads the position most recently published by the audio thread.
    pub fn status(&self) -> TransportStatus {
        self.playhead.read(&self.project)
    }

    /// Destroys data returned from the audio thread.
    pub fn reclaim(&mut self) {
        while self.retired.pop().is_ok() {}
    }

    pub(crate) fn flush(&mut self) {
        self.reclaim();
        if self.send.is_abandoned() {
            self.pending.clear();
            return;
        }
        while let Some(message) = self.pending.pop_front() {
            if let Err(PushError::Full(message)) = self.send.push(message) {
                self.pending.push_front(message);
                break;
            }
        }
    }

    fn push(&mut self, message: Message) {
        self.pending.push_back(message);
        self.flush();
    }
}
