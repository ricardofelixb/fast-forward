use serde::{Deserialize, Serialize};

use super::{CommandError, Project, Track, document::next_id};

/// The effect types supported by the track insert chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InsertKind {
    /// A parametric multiband equalizer.
    Eq,
    /// A stereo compressor with a selectable detector source.
    Compressor,
}

/// One effect in a track's ordered insert chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Insert {
    pub(super) id: String,
    bypassed: bool,
    kind: InsertKind,
}

impl Insert {
    /// Project-wide stable identifier.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Whether the insert is bypassed without removing it from the chain.
    pub const fn bypassed(&self) -> bool {
        self.bypassed
    }

    /// Effect type.
    pub const fn kind(&self) -> InsertKind {
        self.kind
    }
}

impl Track {
    /// Returns inserts in signal order.
    pub fn inserts(&self) -> &[Insert] {
        &self.inserts
    }

    pub(super) fn move_insert(&mut self, id: &str, position: usize) -> Result<(), CommandError> {
        let from = self.insert_index(id)?;
        if !(1..=self.inserts.len()).contains(&position) {
            return Err(CommandError::new(
                "invalid_position",
                format!("insert position must be from 1 to {}.", self.inserts.len()),
                "Pass the final position in this track's chain, counting from 1.",
            ));
        }
        let insert = self.inserts.remove(from);
        self.inserts.insert(position - 1, insert);
        Ok(())
    }

    pub(super) fn remove_insert(&mut self, id: &str) -> Result<(), CommandError> {
        let index = self.insert_index(id)?;
        self.inserts.remove(index);
        Ok(())
    }

    pub(super) fn bypass_insert(&mut self, id: &str, on: bool) -> Result<(), CommandError> {
        let index = self.insert_index(id)?;
        self.inserts[index].bypassed = on;
        Ok(())
    }

    fn insert_index(&self, id: &str) -> Result<usize, CommandError> {
        self.inserts
            .iter()
            .position(|insert| insert.id == id)
            .ok_or_else(|| {
                CommandError::new(
                    "insert_not_found",
                    format!("{} has no insert {id}.", self.id()),
                    "Use ff track insert list to find inserts on the track.",
                )
            })
    }
}

impl Project {
    pub(super) fn add_insert(
        &mut self,
        track: &str,
        kind: InsertKind,
    ) -> Result<String, CommandError> {
        self.track_index(track)?;
        let id = next_id(&mut self.next_id.insert, 'i')?;
        self.track_mut(track)?.inserts.push(Insert {
            id: id.clone(),
            bypassed: false,
            kind,
        });
        Ok(id)
    }
}
