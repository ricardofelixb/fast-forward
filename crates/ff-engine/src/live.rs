//! The device-independent audio callback and its session-side controls.

use std::{sync::Arc, thread, time::Duration};

use ff_core::Project;
use ff_dsp::Mixer;
use rtrb::{Consumer, Producer, PushError, RingBuffer};

pub use crate::transport::{Loop, TransportCommand, TransportStatus};
use crate::transport::{Playhead, Transport};

#[derive(Debug)]
enum Message {
    Transport(TransportCommand),
    Tempo(f64),
    Loop(Loop),
}

/// Owns the mixer and the playback clock on the audio thread.
#[derive(Debug)]
pub struct LiveEngine {
    receive: Consumer<Message>,
    playhead: Arc<Playhead>,
    transport: Transport,
    mixer: Mixer,
}

/// Prepares and sends changes from the session thread.
#[derive(Debug)]
pub struct EngineInput {
    send: Producer<Message>,
    playhead: Arc<Playhead>,
    project: Project,
}

impl LiveEngine {
    /// Allocates the callback state and its control channel before playback.
    pub fn new(project: &Project, rate: u32) -> (Self, EngineInput) {
        let (send, receive) = RingBuffer::new(128);
        let playhead = Arc::new(Playhead::default());
        (
            Self {
                receive,
                playhead: Arc::clone(&playhead),
                transport: Transport::new(project, rate),
                mixer: Mixer::live(project, rate),
            },
            EngineInput {
                send,
                playhead,
                project: project.clone(),
            },
        )
    }

    /// Fills interleaved stereo audio without allocating, freeing, locking or doing IO.
    pub fn process(&mut self, out: &mut [f32]) {
        for _ in 0..self.receive.slots() {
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
        self.project = project.clone();
    }

    /// Reads the position most recently published by the audio thread.
    pub fn status(&self) -> TransportStatus {
        self.playhead.read(&self.project)
    }

    fn push(&mut self, mut message: Message) {
        while !self.send.is_abandoned() {
            match self.send.push(message) {
                Ok(()) => return,
                Err(PushError::Full(value)) => message = value,
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
}
