//! Exactly one stopped processor can be in flight during reactivation.
use clack_host::prelude::{PluginAudioConfiguration, StoppedPluginAudioProcessor};
use rtrb::{Consumer, Producer, RingBuffer};

use super::{Layout, editor::Editor};
use crate::{ClapError, Instance, host::Host, params::ParamChange};

pub(crate) type Stopped = StoppedPluginAudioProcessor<Host>;
type Activated = Result<Stopped, ClapError>;

pub(crate) struct AudioRestart {
    returned: Producer<Stopped>,
    activated: Consumer<Activated>,
}

pub(super) struct Active {
    pub(super) instance: Instance,
    pub(super) offline: bool,
    pub(super) editor: Option<Editor>,
    config: PluginAudioConfiguration,
    layout: Layout,
    pub(super) params: Option<Producer<ParamChange>>,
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
                editor: None,
                config,
                layout,
                params: None,
                returned: from_audio,
                activated,
            },
            AudioRestart {
                returned,
                activated: from_owner,
            },
        )
    }

    pub(super) fn service(&mut self) {
        self.instance.dispatch_callback();
        self.service_editor();
        if let Ok(stopped) = self.returned.pop() {
            self.instance.0.deactivate(stopped);
            let activated = self.activate_again();
            self.activated
                .push(activated)
                .expect("audio waits for the one outstanding restart");
        }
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

    pub(super) fn retire(mut self, stopped: Option<Stopped>, mut audio: AudioRestart) {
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
