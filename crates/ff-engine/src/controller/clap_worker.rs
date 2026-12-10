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
        session.execute_sound_gesture(
            Command::PluginParamSet {
                track: self.track.clone(),
                param: self.param.to_string(),
                value: self.value.to_string(),
                text: false,
                state: None,
            }
            .into(),
            self.gesture,
            self.track,
            self.sound,
        )
    }
}

pub(super) struct ClapWorker {
    send: Sender<Option<Edit>>,
    thread: Option<JoinHandle<()>>,
    replies: Receiver<(Reply, Option<ClapSound>)>,
    // The front edit is the only request dispatched to the worker.
    queued: VecDeque<Edit>,
}

impl ClapWorker {
    pub(super) fn start(session: SessionHandle) -> io::Result<Self> {
        let (send, jobs) = mpsc::channel::<Option<Edit>>();
        let (done, replies) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("ff-controller-clap".into())
            .spawn(move || {
                while let Ok(Some(edit)) = jobs.recv() {
                    if done.send(edit.apply(&session)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            send,
            thread: Some(thread),
            replies,
            queued: VecDeque::new(),
        })
    }

    pub(super) fn busy(&self) -> bool {
        !self.queued.is_empty()
    }

    pub(super) fn target(&self, track: &str, sound: &ClapSound, param: u32) -> Option<f64> {
        self.queued
            .iter()
            .rev()
            .find(|edit| edit.param == param && edit.targets(track, sound))
            .map(|edit| edit.value)
    }

    pub(super) fn queue(&mut self, edit: Edit) -> bool {
        // A new gesture keeps its own final target and its place in undo history.
        if self.queued.len() > 1
            && let Some(last) = self.queued.back_mut()
            && last.gesture == edit.gesture
        {
            last.value = edit.value;
        } else {
            if !self.busy() && self.send.send(Some(edit.clone())).is_err() {
                return false;
            }
            self.queued.push_back(edit);
        }
        true
    }

    pub(super) fn poll(&mut self) -> Option<(Edit, Reply, Option<ClapSound>)> {
        self.complete(self.replies.try_recv().ok()?)
    }

    fn complete(
        &mut self,
        (reply, sound): (Reply, Option<ClapSound>),
    ) -> Option<(Edit, Reply, Option<ClapSound>)> {
        let edit = self.queued.pop_front()?;
        if let Some(sound) = &sound {
            for queued in &mut self.queued {
                if queued.targets(&edit.track, &edit.sound) {
                    queued.sound = sound.clone();
                }
            }
        }
        if let Some(next) = self.queued.front()
            && self.send.send(Some(next.clone())).is_err()
        {
            self.queued.clear();
        }
        Some((edit, reply, sound))
    }
}

impl Drop for ClapWorker {
    fn drop(&mut self) {
        // Finish any last target already accepted before stopping the controller.
        while self.busy()
            && let Ok(reply) = self.replies.recv()
        {
            self.complete(reply);
        }
        drop(self.send.send(None));
        if let Some(thread) = self.thread.take() {
            drop(thread.join());
        }
    }
}
