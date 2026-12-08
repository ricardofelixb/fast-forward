use std::{fs, io::Write, path::Path};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Patch;
use crate::{Block, CommandError, catalog::FACTORY_PREFIX, write_atomic};

const FORMAT: &str = "fast-forward-patch";
const VERSION: u32 = 1;

#[derive(Deserialize, Serialize)]
struct PatchFile<F, P> {
    format: F,
    format_version: u32,
    #[serde(flatten)]
    patch: P,
}

impl Patch {
    /// Reads and validates a standalone version 1 patch file.
    ///
    /// # Errors
    /// Returns an error for unreadable, invalid, or unsupported patch files.
    pub fn load(path: &Path) -> Result<Self, CommandError> {
        let data =
            fs::read(path).map_err(|err| CommandError::patch_file(path, &err.to_string()))?;
        Self::decode_file(path, &data)
    }

    pub(crate) fn decode_file(path: &Path, data: &[u8]) -> Result<Self, CommandError> {
        let file_error = |message: String| CommandError::patch_file(path, &message);
        let file: PatchFile<String, Value> =
            serde_json::from_slice(data).map_err(|err| file_error(err.to_string()))?;
        if file.format != FORMAT {
            return Err(file_error(format!(
                "not a Fast Forward patch (format: {:?})",
                file.format
            )));
        }
        if file.format_version != VERSION {
            return Err(file_error(format!(
                "unsupported patch format version {}; expected {VERSION}",
                file.format_version
            )));
        }
        serde_json::from_value(file.patch).map_err(|err| file_error(err.to_string()))
    }

    /// Returns the first sample path that a standalone sound file cannot carry.
    pub fn external_sample(&self) -> Option<&str> {
        self.blocks()
            .iter()
            .filter_map(Block::sample)
            .find(|sample| !sample.starts_with(FACTORY_PREFIX))
    }

    /// Copies the patch under a new name without changing the graph.
    ///
    /// # Errors
    /// Returns an error if the name is invalid.
    pub fn renamed(&self, name: &str) -> Result<Self, CommandError> {
        crate::check_sound_name(name)?;
        let mut copy = self.clone();
        copy.name = name.into();
        Ok(copy)
    }

    /// Writes a standalone version 1 patch file without overwriting an existing file.
    ///
    /// # Errors
    /// Returns an error if writing fails or the destination already exists.
    pub fn export(&self, path: &Path) -> std::io::Result<()> {
        self.export_file(path, false)
    }

    /// Writes a standalone version 1 patch file, optionally replacing the destination.
    ///
    /// # Errors
    /// Returns an error if writing fails or replacement is disabled and the file exists.
    pub fn export_file(&self, path: &Path, replace: bool) -> std::io::Result<()> {
        write_atomic(path, replace, |file| {
            serde_json::to_writer_pretty(
                &mut *file,
                &PatchFile {
                    format: FORMAT,
                    format_version: VERSION,
                    patch: self,
                },
            )?;
            file.write_all(b"\n")
        })
    }
}
