use std::{
    collections::VecDeque,
    io,
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
};

use ff_core::{ClapSound, Command, GestureId};

use crate::{Reply, SessionHandle};

#[derive(Clone)]
pub(super) struct Edit {
    pub(super) track: String,
    pub(super) sound: ClapSound,
    pub(super) param: u32,
    pub(super) value: f64,
    pub(super) gesture: GestureId,
}

impl Edit {
    pub(super) fn targets(&self, track: &str, sound: &ClapSound) -> bool {
        self.track == track && self.sound.same_revision(sound)
    }

    fn apply(self, session: &SessionHandle) -> (Reply, Option<ClapSound>) {
        session.execute_gesture_checked(
            Command::PluginParamSet {
                track: self.track.clone(),
                param: self.param.to_string(),
                value: self.value.to_string(),
                text: false,
                state: None,
            }
            .into(),
            self.gesture,
            Some((self.track, self.sound)),
        )
    }
}

pub(super) struct ClapWorker {
    thread: Option<(Sender<Edit>, JoinHandle<()>)>,
    replies: Receiver<(Reply, Option<ClapSound>)>,
    active: Option<Edit>,
    queued: VecDeque<Edit>,
}

impl ClapWorker {
    pub(super) fn start(session: SessionHandle) -> io::Result<Self> {
        let (send, jobs) = mpsc::channel::<Edit>();
        let (done, replies) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("ff-controller-clap".into())
            .spawn(move || {
                for edit in jobs {
                    if done.send(edit.apply(&session)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            thread: Some((send, thread)),
            replies,
            active: None,
            queued: VecDeque::new(),
        })
    }

    pub(super) fn busy(&self) -> bool {
        self.active.is_some()
    }

    pub(super) fn target(&self, track: &str, sound: &ClapSound, param: u32) -> Option<f64> {
        self.queued
            .iter()
            .rev()
            .chain(self.active.iter())
            .find(|edit| edit.param == param && edit.targets(track, sound))
            .map(|edit| edit.value)
    }

    pub(super) fn queue(&mut self, edit: Edit) -> bool {
        // A new gesture keeps its own final target and its place in undo history.
        if let Some(last) = self.queued.back_mut()
            && last.gesture == edit.gesture
        {
            last.value = edit.value;
        } else {
            self.queued.push_back(edit);
        }
        self.dispatch()
    }

    pub(super) fn poll(&mut self) -> Option<(Edit, Reply, Option<ClapSound>)> {
        let (reply, sound) = self.replies.try_recv().ok()?;
        let edit = self.active.take()?;
        if let Some(sound) = &sound {
            for queued in &mut self.queued {
                if queued.targets(&edit.track, &edit.sound) {
                    queued.sound = sound.clone();
                }
            }
        }
        self.dispatch();
        Some((edit, reply, sound))
    }

    fn dispatch(&mut self) -> bool {
        if self.active.is_none()
            && let Some(edit) = self.queued.pop_front()
        {
            let Some((send, _)) = &self.thread else {
                return false;
            };
            if send.send(edit.clone()).is_err() {
                return false;
            }
            self.active = Some(edit);
        }
        true
    }
}

impl Drop for ClapWorker {
    fn drop(&mut self) {
        if let Some((send, thread)) = self.thread.take() {
            drop(send);
            drop(thread.join());
        }
    }
}
