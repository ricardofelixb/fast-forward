//! Local text-to-audio generation. Nothing is downloaded until [`generate`] is called.
#![forbid(unsafe_code)]

mod runtime;
mod sa3;

use anyhow::{Result, ensure};

pub use ff_generate_assets::{Download, Model, ModelFile, STABLE_AUDIO_3_MEDIUM};

/// Settings for one generated part.
#[derive(Debug)]
pub struct Request<'a> {
    /// Description of the instrument and part.
    pub prompt: &'a str,
    /// Requested duration in seconds.
    pub seconds: f64,
    /// Seed for the initial latents and the sampler's fresh noise.
    pub seed: u64,
    /// Replacement for the empty prompt in classifier-free guidance.
    pub negative_prompt: Option<&'a str>,
    /// Guidance scale, default 1 (no guidance; negative prompt is ignored).
    pub cfg: Option<f32>,
}

/// Execution provider used for inference.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Backend {
    /// CUDA with ONNX Runtime's CPU placement for unsupported operators.
    Cuda,
    /// ONNX Runtime CPU execution provider only.
    Cpu,
}

/// Stereo audio from one generation request.
#[derive(Debug)]
pub struct Audio {
    /// Sample rate in Hz.
    pub sample_rate: u32,
    /// One `[left, right]` pair per frame.
    pub frames: Vec<[f32; 2]>,
    /// Execution provider used to generate the part.
    pub backend: Backend,
}

/// Synchronous status updates. The caller owns presentation.
#[derive(Debug)]
pub enum Progress<'a> {
    /// Terms or byte counts from preparing the model or native runtime.
    Download(Download),
    /// CUDA setup failed; inference will use CPU instead.
    CpuFallback(&'a anyhow::Error),
}

/// Download and verify the model as needed, then block until one stereo part is ready.
///
/// On Linux x86-64, the runtime is downloaded automatically. `ORT_DYLIB_PATH`
/// overrides it with an ONNX Runtime 1.31 or newer library.
///
/// # Errors
/// Returns an error for invalid input, download or cache errors, or failed inference.
pub fn generate(
    model_id: &str,
    request: &Request<'_>,
    mut progress: impl FnMut(Progress<'_>),
) -> Result<Audio> {
    let model = &STABLE_AUDIO_3_MEDIUM;
    ensure!(model_id == model.id, "unknown model {model_id:?}");
    ensure!(!request.prompt.trim().is_empty(), "empty prompt");
    ensure!(
        request.seconds > 0.0 && request.seconds <= model.max_seconds,
        "duration must be greater than zero and at most {} seconds",
        model.max_seconds
    );
    let cfg = request.cfg.unwrap_or(1.0);
    ensure!(
        cfg.is_finite() && cfg >= 1.0,
        "CFG must be finite and at least 1"
    );
    let runtime = runtime::get(&mut progress)?;
    let assets = ff_generate_assets::prepare(&mut |event| progress(Progress::Download(event)))?;
    sa3::generate(runtime, &assets, request, cfg, &mut progress)
}

/// Whether CUDA setup failed after loading the bundled GPU runtime.
/// A fresh process with `CUDA_VISIBLE_DEVICES=-1` can load the CPU build and retry.
pub fn needs_cpu_restart(error: &anyhow::Error) -> bool {
    error.is::<runtime::CpuRequired>()
}
