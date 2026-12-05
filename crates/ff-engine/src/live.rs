//! The device-independent audio callback and its session-side controls.

use std::{sync::Arc, thread, time::Duration};

use ff_core::Project;
use ff_dsp::{LiveChange, Mixer, Retired, live_changes};
use rtrb::{Consumer, Producer, PushError, RingBuffer};

pub use crate::transport::{Loop, TransportCommand, TransportStatus};
use crate::transport::{Playhead, Transport};

#[derive(Debug)]
enum Message {
    Transport(TransportCommand),
    Tempo(f64),
    Loop(Loop),
    Edit(LiveChange),
}

/// Owns the mixer and the playback clock on the audio thread.
#[derive(Debug)]
pub struct LiveEngine {
    receive: Consumer<Message>,
    retire: Producer<Retired>,
    playhead: Arc<Playhead>,
    transport: Transport,
    mixer: Mixer,
}

/// Prepares and sends changes from the session thread.
#[derive(Debug)]
pub struct EngineInput {
    send: Producer<Message>,
    retired: Consumer<Retired>,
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
                transport: Transport::new(project, rate),
                mixer: Mixer::live(project, rate),
            },
            EngineInput {
                send,
                retired,
                rate,
                playhead,
                project: project.clone(),
            },
        )
    }

    /// Fills interleaved stereo audio without allocating, freeing, locking or doing IO.
    pub fn process(&mut self, out: &mut [f32]) {
        while !self.retire.is_full() {
            let Some(patch) = self.mixer.retired_patch() else {
                break;
            };
            self.retire(patch);
        }
        for _ in 0..self.receive.slots() {
            if self.retire.is_full()
                || matches!(self.receive.peek(), Ok(Message::Edit(change)) if !self.mixer.ready(change))
            {
                break;
            }
            let Ok(message) = self.receive.pop() else {
                break;
            };
            match message {
                Message::Transport(command) => {
                    if self.transport.command(command) {
                        self.mixer.release_live();
                    }
                    self.reposition();
                }
                Message::Tempo(bpm) => {
                    self.transport.tempo(bpm);
                    self.reposition();
                }
                Message::Loop(region) => self.transport.set_loop(region),
                Message::Edit(change) => {
                    let clock = self.transport.clock;
                    if let Some(retired) = self.mixer.change(change, |beat| clock.frame_at(beat)) {
                        self.retire(retired);
                    }
                }
            }
        }
        let (stereo, remainder) = out.as_chunks_mut::<2>();
        for frame in stereo {
            self.wrap();
            if self.transport.playing {
                let clock = self.transport.clock;
                self.mixer.schedule_live(|beat| clock.frame_at(beat));
            }
            self.mixer.process(frame);
            self.transport.advance();
        }
        remainder.fill(0.0);
        self.wrap();
        self.playhead.publish(&self.transport);
    }

    fn retire(&mut self, data: Retired) {
        self.retire
            .push(data)
            .expect("only the audio thread fills checked return slots");
    }

    fn reposition(&mut self) {
        let clock = self.transport.clock;
        self.mixer.position_live(|beat| clock.frame_at(beat));
    }

    fn wrap(&mut self) {
        if self.transport.wrap() {
            self.mixer.release_live();
            self.reposition();
        }
    }
}

impl EngineInput {
    /// Queues a transport action.
    pub fn transport(&mut self, command: TransportCommand) {
        self.push(Message::Transport(command));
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

    fn push(&mut self, mut message: Message) {
        while !self.send.is_abandoned() {
            self.reclaim();
            match self.send.push(message) {
                Ok(()) => return,
                Err(PushError::Full(value)) => message = value,
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
}
