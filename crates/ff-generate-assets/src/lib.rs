//! Verified local model assets for Fast Forward.
#![forbid(unsafe_code)]

mod cache;
mod models_dir;
mod runtime;
mod samel;

pub use models_dir::{ModelsDir, models_dir, reset_models_dir, set_models_dir};
pub use runtime::{prepare_cpu, prepare_cuda, prepare_gpu};

use std::path::PathBuf;

use anyhow::{Context, Result};

/// Metadata for a bundled model.
#[derive(Debug)]
pub struct Model {
    /// Stable ID, also used as the cache directory name.
    pub id: &'static str,
    /// Display name.
    pub name: &'static str,
    /// Terms to show before downloading.
    pub license: &'static str,
    /// Repository containing the official exports.
    pub repository: &'static str,
    /// Immutable model repository revision.
    pub revision: &'static str,
    /// Required files, relative to the repository and revision.
    pub files: &'static [ModelFile],
    /// Output sample rate in Hz.
    pub sample_rate: u32,
    /// Maximum duration in seconds.
    pub max_seconds: f64,
}

/// One pinned downloadable asset.
#[derive(Debug)]
pub struct ModelFile {
    /// Path in the model repository or name of the runtime archive.
    pub path: &'static str,
    /// Expected size in bytes.
    pub bytes: u64,
    /// Lowercase hexadecimal SHA-256.
    pub sha256: &'static str,
}

/// Asset download updates. The caller owns presentation.
#[derive(Debug)]
pub enum Download {
    /// Terms to show before receiving the first asset.
    License(&'static str),
    /// Asset being downloaded and bytes received so far.
    Bytes(&'static ModelFile, u64),
}

const DIT: &str = "onnx/sa3-m/dit_fp16.onnx";
const ENCODER: &str = "onnx/t5gemma/encoder.onnx";
const TOKENIZER: &str = "tokenizer.model";
const DECODER: ModelFile = ModelFile {
    path: "onnx/same-l/dec_fp16.onnx",
    bytes: 1_192_532_027,
    sha256: "3f76e79f27e5f33161b314d0c89b484d96106646dac594f5eaf4a74bf65a8d26",
};

/// Stability AI's ungated optimized Stable Audio 3 Medium export.
pub static STABLE_AUDIO_3_MEDIUM: Model = Model {
    id: "stable-audio-3-medium",
    name: "Stable Audio 3 Medium",
    license: concat!(
        include_str!("../vendor/license.md"),
        "\n\n",
        include_str!("../vendor/license-gemma.md")
    ),
    repository: "stabilityai/stable-audio-3-optimized",
    revision: "30cb2644da54bfa63275d1bc7f1fa67fc718680f",
    files: &[
        ModelFile {
            path: TOKENIZER,
            bytes: 4_241_003,
            sha256: "61a7b147390c64585d6c3543dd6fc636906c9af3865a5548f27f31aee1d4c8e2",
        },
        ModelFile {
            path: ENCODER,
            bytes: 620_393_530,
            sha256: "dc79684b14c9d5647bf3e7870f388837ac4b8d6708ea3ead82a37a0b39803084",
        },
        ModelFile {
            path: DIT,
            bytes: 4_245_500,
            sha256: "ede6d4f1a61859cc8e75bf6f3b6d8d6e2cf508a8afd7e3051abe99c850aeed15",
        },
        ModelFile {
            path: "onnx/sa3-m/dit_fp16.onnx.data",
            bytes: 2_906_724_352,
            sha256: "a038ae6d82c4be77578c2874ea3edc8e7dda2be2e9c605abfeea1ead997e9035",
        },
        DECODER,
    ],
    sample_rate: 44_100,
    max_seconds: 380.0,
};

/// Verified files ready for ONNX Runtime.
#[derive(Debug)]
pub struct Assets {
    /// `SentencePiece` tokenizer.
    pub tokenizer: PathBuf,
    /// `T5Gemma` text encoder.
    pub encoder: PathBuf,
    /// `DiT` denoiser graph, beside its weights.
    pub dit: PathBuf,
    /// Decoder derived from the verified official export.
    pub decoder: PathBuf,
}

/// Verify the bundled model's cache and download or derive missing assets.
///
/// # Errors
/// Returns an error if download, verification, conversion, or cache I/O fails.
pub fn prepare(progress: &mut impl FnMut(Download)) -> Result<Assets> {
    let (dir, lock) = cache::prepare(&STABLE_AUDIO_3_MEDIUM, progress)?;
    let decoder = samel::cached(&dir, &dir.join(DECODER.path), DECODER.sha256)
        .context("preparing SAME-L for ONNX Runtime")?;
    drop(lock);
    Ok(Assets {
        tokenizer: dir.join(TOKENIZER),
        encoder: dir.join(ENCODER),
        dit: dir.join(DIT),
        decoder,
    })
}
