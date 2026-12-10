//! Exactly one stopped processor can be in flight during reactivation.
use std::{io, sync::atomic::Ordering, time::Instant};

use clack_host::prelude::{PluginAudioConfiguration, StoppedPluginAudioProcessor};
use rtrb::{Consumer, Producer, RingBuffer};

use super::{Layout, Rendered, Reply, editor::Editor, retired};
use crate::{
    ClapError, Edit, Instance, LiveEdit, Param,
    host::Host,
    offline::{BlockResult, Processing, RESTART_WAIT, RenderBlock, RetiringAudio, restart_timeout},
    params::ParamChange,
    state::CONTROL_WAIT,
};

pub(crate) type Stopped = StoppedPluginAudioProcessor<Host>;
type Activated = Result<Stopped, ClapError>;

pub(crate) struct AudioRestart {
    returned: Producer<Stopped>,
    activated: Consumer<Activated>,
}

struct PendingEdit {
    change: ParamChange,
    previous: Param,
    ticket: u64,
    deadline: Instant,
    reply: Reply<LiveEdit>,
}

impl PendingEdit {
    fn finish(self, instance: &mut Instance, applied: bool) {
        let (id, value) = self.change;
        let result = if applied {
            instance.param(id).map(|param| LiveEdit::Applied {
                param,
                previous: Box::new(self.previous),
            })
        } else {
            Ok(LiveEdit::Fallback {
                id: id.get(),
                value,
            })
        };
        let _sent = self.reply.send(result);
    }
}

pub(super) struct Active {
    pub(super) instance: Instance,
    pub(super) offline: bool,
    pub(super) offline_audio: Option<Processing>,
    pub(super) editor: Option<Editor>,
    config: PluginAudioConfiguration,
    layout: Layout,
    pub(super) params: Option<Producer<ParamChange>>,
    params_sent: u64,
    edit: Option<PendingEdit>,
    returned: Consumer<Stopped>,
    activated: Producer<Activated>,
}

impl Active {
    pub(super) fn new(
        instance: Instance,
        config: PluginAudioConfiguration,
        layout: Layout,
        offline: bool,
    ) -> (Self, AudioRestart) {
        let (returned, from_audio) = RingBuffer::new(1);
        let (activated, from_owner) = RingBuffer::new(1);
        (
            Self {
                instance,
                offline,
                offline_audio: None,
                editor: None,
                config,
                layout,
                params: None,
                params_sent: 0,
                edit: None,
                returned: from_audio,
                activated,
            },
            AudioRestart {
                returned,
                activated: from_owner,
            },
        )
    }

    pub(super) fn queue_param(&mut self, change: ParamChange) -> bool {
        if self
            .params
            .as_mut()
            .is_some_and(|params| params.push(change).is_ok())
        {
            self.params_sent += 1;
            true
        } else {
            false
        }
    }

    pub(super) fn supersede_params(&self) {
        if matches!(self.layout, Layout::Instrument(_)) {
            self.instance
                .signals()
                .params_superseded
                .store(self.params_sent, Ordering::Release);
        }
    }

    pub(super) fn request_edit(active: Option<&mut Self>, edit: Edit, reply: Reply<LiveEdit>) {
        if let Some(active) = active {
            active.edit_param(edit, reply);
        } else {
            let _sent = reply.send(Err(ClapError::Owner(io::Error::other(
                "instance has retired",
            ))));
        }
    }

    fn edit_param(&mut self, edit: Edit, reply: Reply<LiveEdit>) {
        if !matches!(self.layout, Layout::Instrument(_)) || self.edit.is_some() {
            let _sent = reply.send(Err(ClapError::Owner(io::Error::other(
                "instrument cannot accept a parameter edit",
            ))));
            return;
        }
        let (change, previous) = match self.instance.resolve_param(edit) {
            Ok(resolved) => resolved,
            Err(error) => {
                let _sent = reply.send(Err(error));
                return;
            }
        };
        let mut pending = PendingEdit {
            change,
            previous,
            ticket: 0,
            deadline: Instant::now() + CONTROL_WAIT,
            reply,
        };
        let restarting = self.deactivate_for_restart();
        if !self.instance.0.is_active() {
            self.flush_edit(pending);
        } else if self.queue_param(change) {
            pending.ticket = self.params_sent;
            self.edit = Some(pending);
        } else {
            pending.finish(&mut self.instance, false);
        }
        if restarting {
            self.reactivate();
        }
    }

    pub(super) fn service(&mut self) {
        self.instance.dispatch_callback();
        self.service_editor();
        let restarting = self.deactivate_for_restart();
        self.service_edit(restarting);
        if restarting {
            self.reactivate();
        }
    }

    pub(super) fn render_offline(
        active: Option<&mut Self>,
        mut block: RenderBlock,
        reply: &Reply<Rendered>,
    ) {
        let result = active
            .ok_or_else(retired)
            .and_then(|active| active.process_offline(&mut block));
        let _sent = reply.send(Ok((block.buffers, result)));
    }

    fn process_offline(&mut self, block: &mut RenderBlock) -> Result<BlockResult, ClapError> {
        let mut audio = self.offline_audio.take().ok_or(ClapError::RenderSettings)?;
        let result = (|| {
            let signals = self.instance.signals();
            // Observe requests before the next block. Service restart on this same
            // thread instead of waiting for another owner to reactivate the plugin.
            self.service();
            let deadline = Instant::now() + RESTART_WAIT;
            let mut restarted = false;
            while !audio.ready_to_process(&signals)? {
                if Instant::now() >= deadline {
                    return Err(restart_timeout());
                }
                self.service();
                restarted = true;
            }
            let (status, tail) = audio.block(
                &signals,
                &mut block.buffers,
                block.time,
                block.span.clone(),
                block.reset,
            )?;
            Ok((status, tail, restarted))
        })();
        self.offline_audio = Some(audio);
        result
    }

    pub(super) fn stop_offline(active: Option<&mut Self>, reply: &Reply<()>) {
        let result = active.ok_or_else(retired).and_then(|active| {
            active
                .offline_audio
                .as_mut()
                .ok_or(ClapError::RenderSettings)
                .map(Processing::stop)
        });
        let _sent = reply.send(result);
    }

    fn service_edit(&mut self, restarting: bool) {
        let Some(edit) = &self.edit else { return };
        let signals = self.instance.signals();
        let drained = signals.params_drained.load(Ordering::Acquire);
        let superseded = signals.params_superseded.load(Ordering::Relaxed);
        if drained >= edit.ticket || superseded >= edit.ticket || Instant::now() >= edit.deadline {
            let edit = self.edit.take().expect("a parameter edit was pending");
            let applied = drained >= edit.ticket
                && superseded < edit.ticket
                && signals.params_failed.load(Ordering::Relaxed) < edit.ticket;
            edit.finish(&mut self.instance, applied);
        } else if restarting && edit.ticket == drained.max(superseded) + 1 {
            // If no older value is waiting for audio, flush now and skip
            // the queued copy when processing resumes.
            let edit = self.edit.take().expect("a parameter edit was pending");
            signals
                .params_superseded
                .store(edit.ticket, Ordering::Release);
            self.flush_edit(edit);
        }
    }

    fn flush_edit(&mut self, edit: PendingEdit) {
        match self.instance.flush_param(edit.change) {
            Ok(()) => edit.finish(&mut self.instance, true),
            Err(error) => {
                let _sent = edit.reply.send(Err(error));
            }
        }
    }

    fn deactivate_for_restart(&mut self) -> bool {
        if let Ok(stopped) = self.returned.pop() {
            self.instance.0.deactivate(stopped);
            true
        } else {
            false
        }
    }

    fn reactivate(&mut self) {
        let activated = self.activate_again();
        self.activated
            .push(activated)
            .expect("audio waits for the one outstanding restart");
    }

    fn activate_again(&mut self) -> Activated {
        match &self.layout {
            Layout::Instrument(dialect) if self.instance.instrument_dialect()? != *dialect => {
                return Err(ClapError::NoteLayout);
            }
            Layout::Effect(ports) if self.instance.effect_layout()? != *ports => {
                return Err(ClapError::EffectLayout);
            }
            _ => {}
        }
        Ok(self.instance.0.activate(|_, _| (), self.config)?)
    }

    pub(super) fn retire(mut self, live: Option<RetiringAudio>) {
        let (stopped, mut audio) = live
            .or_else(|| self.offline_audio.take().map(Processing::retire))
            .expect("an activated instance has an audio restart exchange");
        self.close_editor();
        self.instance.dispatch_callback();
        // Once audio hands over its end, the processor can be in either
        // direction of the exchange, or absent after a failed activation.
        if let Some(stopped) = stopped
            .or_else(|| self.returned.pop().ok())
            .or_else(|| audio.resume().and_then(Result::ok))
        {
            self.instance.0.deactivate(stopped);
        }
        self.instance.dispatch_callback();
    }
}

impl AudioRestart {
    pub(crate) fn quiesced(&mut self, stopped: Stopped) {
        self.returned
            .push(stopped)
            .expect("audio holds only one processor");
    }

    pub(crate) fn resume(&mut self) -> Option<Activated> {
        self.activated.pop().ok()
    }
}
