use std::{
    io::{self, Write},
    sync::{Arc, atomic::Ordering, mpsc},
    thread,
    time::{Duration, Instant},
};

use clack_extensions::state::PluginState;
use clack_host::prelude::ClapId;

use crate::{
    ClapError, Edit, Instance, LiveEdit, Param,
    host::{PROCESS, Signals},
    owner::{Mailbox, Message},
};

// Same decoded limit as the project format.
const LIMIT: usize = 16 * 1024 * 1024;
const TOO_LARGE: &str = "state exceeds 16 MiB";
pub(crate) const CONTROL_WAIT: Duration = Duration::from_millis(250);

/// A control-side reference to one generation of a hosted instance.
#[derive(Clone, Debug)]
pub struct StateHandle {
    pub(crate) token: u64,
    pub(crate) owner: Mailbox,
    pub(crate) signals: Arc<Signals>,
}

/// The serialized sound and the notification generation sampled before saving it.
#[derive(Debug)]
pub struct StateSnapshot {
    /// Notifications received after this generation remain unsaved.
    pub generation: u64,
    /// No bytes means the plugin does not provide the state extension.
    pub bytes: Option<Arc<[u8]>>,
}

impl StateHandle {
    /// Whether these handles belong to the same live instance.
    pub fn same_instance(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.signals, &other.signals)
    }

    /// Current notification generation of this instance.
    pub fn generation(&self) -> u64 {
        self.signals.generation.load(Ordering::Acquire)
    }

    /// Whether the owner has forwarded a request for a processing block.
    /// Live audio already supplies blocks while stopped. This does not start a device.
    pub fn process_requested(&self) -> bool {
        self.signals.processing_requests.load(Ordering::Acquire) & PROCESS != 0
    }

    /// Reads the current parameters on the plugin's main thread.
    ///
    /// # Errors
    /// Returns an error if the instance has retired or does not expose parameters.
    pub fn params(&self) -> Result<Vec<Param>, ClapError> {
        self.owner
            .request(|reply| Message::Params(self.token, reply))
    }

    /// Reads the activated plugin's latency in frames on its main thread.
    /// Plugins without the latency extension report zero.
    ///
    /// # Errors
    /// Returns an error if the instance has retired or the owner has stopped.
    pub fn latency(&self) -> Result<u32, ClapError> {
        self.owner
            .request(|reply| Message::Latency(self.token, reply))
    }

    /// Edits a parameter on the hosted instrument or effect. A full queue or unresponsive
    /// audio processor returns a resolved plain value for the saved-state fallback.
    ///
    /// # Errors
    /// Returns an error if the edit is invalid or the instance cannot accept edits.
    pub fn edit_param(&self, edit: Edit) -> Result<LiveEdit, ClapError> {
        self.owner
            .request(|reply| Message::EditLiveParam(self.token, edit, reply))
    }

    /// Queues an already validated plain parameter value for the next block.
    /// Returns `false` if the queue is full or the instance cannot accept changes.
    /// A queued value is not reflected in state until audio processes the block.
    ///
    /// # Errors
    /// Returns an error if the ID or value is invalid or the owner has stopped.
    pub fn queue_param(&self, id: u32, value: f64) -> Result<bool, ClapError> {
        let id = ClapId::from_raw(id).ok_or(ClapError::UnknownParam(id))?;
        if !value.is_finite() {
            return Err(ClapError::RenderSettings);
        }
        self.owner
            .request(|reply| Message::QueueParam(self.token, (id, value), reply))
    }

    /// Loads state on the plugin's main thread and returns its notification generation
    /// immediately after the load.
    ///
    /// # Errors
    /// Returns an error if the instance has retired or rejects the state.
    pub fn load(&self, bytes: Arc<[u8]>) -> Result<u64, ClapError> {
        self.owner
            .request(|reply| Message::Load(self.token, bytes, reply))
    }

    /// Captures the state on the plugin's main thread; unsupported state is absent.
    ///
    /// # Errors
    /// Returns an error if the instance has retired or its plugin fails to save.
    pub fn snapshot(&self) -> Result<StateSnapshot, ClapError> {
        let deadline = Instant::now() + CONTROL_WAIT;
        let generation = loop {
            let generation = self.generation();
            if self.signals.pending_flush().is_none() {
                break generation;
            }
            if Instant::now() >= deadline {
                return Err(ClapError::StateSave("parameter flush timed out"));
            }
            thread::sleep(Duration::from_millis(1));
        };
        let (reply, result) = mpsc::sync_channel(0);
        let retired = |_| ClapError::StateSave("instance is no longer available");
        self.owner
            .send(Message::Save(self.token, reply))
            .map_err(retired)?;
        let bytes = result
            .recv()
            .map_err(|_closed| ClapError::StateSave("owner is no longer available"))??;
        Ok(StateSnapshot { generation, bytes })
    }
}

impl Instance {
    pub(crate) fn restore_state(&mut self, mut bytes: &[u8]) -> Result<(), ClapError> {
        if bytes.len() > LIMIT {
            return Err(ClapError::StateLoad(TOO_LARGE));
        }
        let plugin = self.0.plugin_handle();
        let state = plugin
            .get_extension::<PluginState>()
            .ok_or(ClapError::StateLoad("plugin has no state extension"))?;
        state
            .load(&plugin, &mut bytes)
            .map_err(|_rejected| ClapError::StateLoad("plugin rejected the stream"))
    }

    pub(crate) fn save_state(&mut self) -> Result<Option<Vec<u8>>, ClapError> {
        let plugin = self.0.plugin_handle();
        let Some(state) = plugin.get_extension::<PluginState>() else {
            return Ok(None);
        };
        let mut writer = Bounded::default();
        let result = state.save(&plugin, &mut writer);
        if writer.overflow {
            return Err(ClapError::StateSave(TOO_LARGE));
        }
        result.map_err(|_rejected| ClapError::StateSave("plugin rejected the stream"))?;
        Ok(Some(writer.bytes))
    }
}

#[derive(Default)]
struct Bounded {
    bytes: Vec<u8>,
    overflow: bool,
}

impl Write for Bounded {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.overflow || buf.len() > LIMIT - self.bytes.len() {
            self.overflow = true;
            return Err(io::Error::other(TOO_LARGE));
        }
        self.bytes.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_stream_overflow_is_sticky_and_never_truncates_a_write() {
        let mut stream = Bounded {
            bytes: vec![0; LIMIT - 1],
            overflow: false,
        };
        assert!(stream.write_all(&[1, 2]).is_err());
        assert_eq!(stream.bytes.len(), LIMIT - 1);
        assert!(stream.overflow);
        assert!(stream.write_all(&[1]).is_err());
    }
}
