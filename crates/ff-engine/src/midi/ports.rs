use std::{
    fmt,
    time::{Duration, Instant},
};

use midir::{MidiInput, MidiInputConnection, MidiInputPort};
use serde::{Deserialize, Serialize};

use crate::{RequestError, live::EngineInput};

use super::MidiRouter;

const CLIENT: &str = "Fast Forward MIDI";

/// A sequencer port that can send MIDI to Fast Forward.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct MidiPortStatus {
    /// Full name reported by the backend.
    pub name: String,
    /// Whether this session is listening to the port.
    pub connected: bool,
}

/// MIDI input state when the session has not disabled it.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct MidiStatus {
    /// Visible ports, in name order.
    pub ports: Vec<MidiPortStatus>,
    /// Note events dropped since startup.
    pub dropped: u64,
}

struct Port {
    name: String,
    source: MidiInputPort,
    connection: Option<MidiInputConnection<MidiRouter>>,
}

pub(crate) struct Ports {
    discovery: Option<MidiInput>,
    available: Vec<Port>,
    next_poll: Instant,
}

impl fmt::Debug for Ports {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ports")
            .field("ports", &self.list())
            .finish_non_exhaustive()
    }
}

impl Ports {
    pub(crate) fn open(engine: &mut EngineInput) -> Self {
        let mut ports = Self {
            discovery: None,
            available: Vec::new(),
            next_poll: Instant::now(),
        };
        ports.rescan(engine);
        ports
    }

    pub(crate) fn poll(&mut self) {
        if self.discovery.is_some() && Instant::now() >= self.next_poll {
            self.refresh();
        }
    }

    pub(crate) fn refresh(&mut self) {
        self.next_poll = Instant::now() + Duration::from_millis(100);
        let Some(discovery) = &self.discovery else {
            return;
        };
        let mut previous = std::mem::take(&mut self.available);
        for source in discovery.ports() {
            let Ok(name) = discovery.port_name(&source) else {
                continue;
            };
            if name == CLIENT
                || name
                    .strip_prefix(CLIENT)
                    .is_some_and(|rest| rest.starts_with(':'))
            {
                continue;
            }
            let connection = previous
                .iter_mut()
                .find(|port| port.source == source && port.name == name)
                .and_then(|port| port.connection.take());
            self.available.push(Port {
                name,
                source,
                connection,
            });
        }
        // Dropping a vanished port's producer releases the keys held by that port.
        self.available.sort_by(|a, b| a.name.cmp(&b.name));
    }

    pub(crate) fn rescan(&mut self, engine: &mut EngineInput) {
        if self.discovery.is_none() {
            self.discovery = MidiInput::new(CLIENT).ok();
        }
        self.refresh();
        for port in &mut self.available {
            if !port.name.contains("Midi Through") {
                drop(port.connect(engine));
            }
        }
    }

    pub(crate) fn connect(
        &mut self,
        name: &str,
        engine: &mut EngineInput,
    ) -> Result<(), RequestError> {
        self.refresh();
        let name_lower = name.to_lowercase();
        let mut matches = self
            .available
            .iter_mut()
            .filter(|port| port.name.to_lowercase().contains(&name_lower));
        if let Some(port) = matches.next()
            && matches.next().is_none()
        {
            return port.connect(engine);
        }
        let names: Vec<_> = self
            .available
            .iter()
            .map(|port| port.name.as_str())
            .collect();
        let available = if names.is_empty() {
            "none".into()
        } else {
            names.join(", ")
        };
        Err(RequestError::new(
            "midi_port_match",
            format!("{name:?} did not match exactly one MIDI port. Available ports: {available}."),
            "Pass a unique part of a name from fast-forward midi list.",
        ))
    }

    pub(crate) fn list(&self) -> Vec<MidiPortStatus> {
        self.available
            .iter()
            .map(|port| MidiPortStatus {
                name: port.name.clone(),
                connected: port.connection.is_some(),
            })
            .collect()
    }
}

impl Port {
    fn connect(&mut self, engine: &mut EngineInput) -> Result<(), RequestError> {
        if self.connection.is_some() {
            return Ok(());
        }
        let error = |cause: &dyn fmt::Display| {
            RequestError::new(
                "midi_connect",
                format!("could not connect MIDI port {}: {cause}.", self.name),
                "Check fast-forward midi list and try fast-forward midi rescan.",
            )
        };
        let input = MidiInput::new(CLIENT).map_err(|cause| error(&cause))?;
        let connection = input
            .connect(
                &self.source,
                CLIENT,
                |_, bytes, router| router.handle(bytes),
                engine.midi_router(),
            )
            .map_err(|cause| error(&cause))?;
        self.connection = Some(connection);
        Ok(())
    }
}
