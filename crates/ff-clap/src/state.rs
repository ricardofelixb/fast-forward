use std::{
    io::{self, Write},
    sync::{Arc, mpsc},
};

use clack_extensions::state::PluginState;

use crate::{ClapError, Instance, owner::Message};

// Same decoded limit as the project format.
const LIMIT: usize = 16 * 1024 * 1024;
const TOO_LARGE: &str = "state exceeds 16 MiB";

/// A control-side reference to one generation of a hosted instance.
#[derive(Clone, Debug)]
pub struct StateHandle {
    pub(crate) token: u64,
    pub(crate) owner: mpsc::Sender<Message>,
}

impl StateHandle {
    /// Captures the state on the plugin's main thread; unsupported state is absent.
    ///
    /// # Errors
    /// Returns an error if the instance has retired or its plugin fails to save.
    pub fn snapshot(&self) -> Result<Option<Arc<[u8]>>, ClapError> {
        let (reply, result) = mpsc::sync_channel(0);
        let retired = |_| ClapError::StateSave("instance is no longer available");
        self.owner
            .send(Message::Save(self.token, reply))
            .map_err(retired)?;
        result
            .recv()
            .map_err(|_closed| ClapError::StateSave("owner is no longer available"))?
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

    pub(crate) fn save_state(&mut self) -> Result<Option<Arc<[u8]>>, ClapError> {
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
        Ok(Some(writer.bytes.into()))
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
