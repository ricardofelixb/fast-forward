use serde::{Deserialize, Serialize};

use crate::Pitch;

/// A named map from receive notes to patch graphs and play pitches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kit {
    pub(super) name: String,
    pub(super) pads: Vec<Pad>,
}

impl Kit {
    /// Returns the sound name used in assignments.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the pads in ascending receive-note order.
    pub fn pads(&self) -> &[Pad] {
        &self.pads
    }
}

/// One playable pad in a kit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pad {
    /// The note that triggers the pad.
    pub note: Pitch,
    /// The pad's display label.
    pub label: String,
    /// The reference to a patch graph.
    pub patch: String,
    /// The pitch passed to the graph.
    pub pitch: Pitch,
}

/// Returns the read-only embedded kits in catalog order.
pub const fn factory_kits() -> &'static [Kit] {
    &[]
}
