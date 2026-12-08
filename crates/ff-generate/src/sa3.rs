//! Stable Audio 3 Medium, using the official optimized export contracts.

mod sampler;

use std::{env, path::Path, sync::Arc};

use anyhow::{Context, Result, ensure};
use ff_generate_assets::Assets;
use half::f16;
use once_cell::sync::OnceCell;
use ort::{environment::Environment, ep, error::ErrorCode, session::Session, value::TensorRef};
use sentencepiece_rs::SentencePieceProcessor;

use crate::{Audio, Backend, Progress, Request, STABLE_AUDIO_3_MEDIUM};

const RATE: u32 = STABLE_AUDIO_3_MEDIUM.sample_rate;
const HOP: usize = 4096;
const CHANNELS: usize = 256;
const TOKENS: usize = 256;
const HIDDEN: usize = 768;

pub(super) fn runtime() -> Result<&'static Environment> {
    static ENV: OnceCell<Environment> = OnceCell::new();
    ENV.get_or_try_init(|| {
        use env::consts::{DLL_PREFIX, DLL_SUFFIX};
        let name = format!("{DLL_PREFIX}onnxruntime{DLL_SUFFIX}");
        let path = env::var_os("ORT_DYLIB_PATH")
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| name.into());
        Ok(ort::init_from(&path)
            .context("loading ONNX Runtime (set ORT_DYLIB_PATH to its shared library)")?
            .with_name("fast-forward")
            .with_telemetry(false)
            .with_logger(Arc::new(|_, _, _, _, _| {}))
            .build()?)
    })
}

pub(super) fn generate(
    env: &Environment,
    assets: &Assets,
    request: &Request<'_>,
    cfg: f32,
    progress: &mut impl FnMut(Progress<'_>),
) -> Result<Audio> {
    let tokenizer = SentencePieceProcessor::open(&assets.tokenizer)?;
    match infer(env, assets, &tokenizer, request, cfg, Backend::Cuda) {
        Err(cuda) if cuda.is::<CudaSetup>() => {
            progress(Progress::CpuFallback(&cuda));
            infer(env, assets, &tokenizer, request, cfg, Backend::Cpu)
                .with_context(|| format!("CPU fallback after CUDA failed: {cuda:#}"))
        }
        result => result,
    }
}

#[derive(Debug)]
struct CudaSetup;

impl std::fmt::Display for CudaSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("setting up CUDA")
    }
}

fn session(env: &Environment, file: &Path, backend: Backend) -> Result<Session> {
    use ErrorCode::{DeviceReset, ExecutionProviderFailure, GenericFailure, RuntimeException};
    let mut builder = Session::builder(env)?;
    if backend == Backend::Cuda {
        builder = builder
            .with_execution_providers([ep::CUDA::default().build().error_on_failure()])
            .map_err(ort::Error::<()>::from)
            .context(CudaSetup)?;
    }
    let result = builder.commit_from_file(file);
    if backend == Backend::Cuda
        && result.as_ref().is_err_and(|err| match err.code() {
            ExecutionProviderFailure | DeviceReset => true,
            // ORT also reports CUDA call failures such as cudaSetDevice as ORT_FAIL.
            GenericFailure | RuntimeException => {
                err.message().contains("cuda_call.cc:") && err.message().contains(" ; GPU=")
            }
            _ => false,
        })
    {
        return result.context(CudaSetup);
    }
    result.with_context(|| format!("loading {}", file.display()))
}

struct Text {
    hidden: Vec<f32>,
    mask: [f32; TOKENS],
}

fn encode(encoder: &mut Session, tokenizer: &SentencePieceProcessor, prompt: &str) -> Result<Text> {
    let pad = tokenizer
        .pad_id()
        .context("T5Gemma tokenizer has no padding token")?;
    let mut ids = [i64::try_from(pad)?; TOKENS];
    let mut mask = [0_i64; TOKENS];
    // T5Gemma's config adds neither BOS nor EOS.
    for ((id, mask), token) in ids
        .iter_mut()
        .zip(&mut mask)
        .zip(tokenizer.encode_to_ids(prompt)?)
    {
        *id = i64::try_from(token)?;
        *mask = 1;
    }
    let outputs = encoder.run(ort::inputs![
        "input_ids" => TensorRef::from_array_view(([1, TOKENS], &ids[..]))?,
        "attention_mask" => TensorRef::from_array_view(([1, TOKENS], &mask[..]))?,
    ])?;
    let (shape, hidden) = outputs
        .get("hidden_states")
        .context("missing T5Gemma output")?
        .try_extract_tensor::<f32>()?;
    ensure!(
        **shape == [1, 256, 768],
        "unexpected T5Gemma output shape: {shape}"
    );
    Ok(Text {
        hidden: hidden.to_vec(),
        mask: mask.map(|v| if v == 0 { 0.0 } else { 1.0 }),
    })
}

fn infer(
    env: &Environment,
    assets: &Assets,
    tokenizer: &SentencePieceProcessor,
    request: &Request<'_>,
    cfg: f32,
    backend: Backend,
) -> Result<Audio> {
    let mut encoder = session(env, &assets.encoder, backend)?;
    let text = encode(&mut encoder, tokenizer, request.prompt).context("encoding prompt")?;
    let negative_prompt = request.negative_prompt.unwrap_or_default();
    let negative = (cfg > 1.0)
        .then(|| encode(&mut encoder, tokenizer, negative_prompt))
        .transpose()
        .context("encoding negative prompt")?;
    drop(encoder);

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "duration is validated and bounded by 380 seconds"
    )]
    let frames = (request.seconds * f64::from(RATE)).round().max(1.0) as usize;
    let length = frames.div_ceil(HOP);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the graph takes f32 seconds in the validated range"
    )]
    let seconds = request.seconds as f32;
    let mut dit = session(env, &assets.dit, backend)?;
    let latent = denoise(
        &mut dit,
        &text,
        negative.as_ref(),
        cfg,
        seconds,
        length,
        request.seed,
    )?;
    drop(dit);

    let mut decoder = session(env, &assets.decoder, backend)?;
    let frames = decode(&mut decoder, &latent, length, frames).context("decoding SAME-L audio")?;
    Ok(Audio {
        sample_rate: RATE,
        frames,
        backend,
    })
}

fn denoise(
    dit: &mut Session,
    text: &Text,
    negative: Option<&Text>,
    cfg: f32,
    seconds: f32,
    length: usize,
    seed: u64,
) -> Result<Vec<f32>> {
    let mut rng = fastrand::Rng::with_seed(seed);
    let mut noise = || {
        // Box–Muller, with 1-u in (0,1] to keep the logarithm finite.
        (-2.0 * (1.0 - rng.f32()).ln()).sqrt() * (std::f32::consts::TAU * rng.f32()).cos()
    };
    let mut x: Vec<_> = (0..CHANNELS * length).map(|_| noise()).collect();
    let local = vec![0.0_f32; (CHANNELS + 1) * length];
    for step in sampler::schedule(length).windows(2) {
        let (t, next) = (step[0], step[1]);
        let velocity = predict(dit, text, seconds, length, &local, &x, t)?;
        let uncond = negative
            .map(|text| -> Result<Vec<f32>> {
                let velocity = predict(dit, text, seconds, length, &local, &x, t)?;
                Ok(x.iter().zip(velocity).map(|(&x, v)| x - t * v).collect())
            })
            .transpose()?;
        sampler::pingpong(
            &mut x,
            &velocity,
            t,
            next,
            |cond| {
                if let Some(uncond) = uncond {
                    sampler::guidance(cond, &uncond, cfg);
                }
            },
            &mut noise,
        );
        ensure!(
            x.iter().all(|v| v.is_finite()),
            "SA3 sampler produced non-finite latents at t={t}"
        );
    }
    Ok(x)
}

fn predict(
    dit: &mut Session,
    text: &Text,
    seconds: f32,
    length: usize,
    local: &[f32],
    x: &[f32],
    t: f32,
) -> Result<Vec<f32>> {
    let outputs = dit
        .run(ort::inputs![
            "x" => TensorRef::from_array_view(([1, CHANNELS, length], x))?,
            "t" => TensorRef::from_array_view(([1], &[t][..]))?,
            "t5_hidden" => TensorRef::from_array_view(([1, TOKENS, HIDDEN], &text.hidden[..]))?,
            "t5_mask" => TensorRef::from_array_view(([1, TOKENS], &text.mask[..]))?,
            "seconds_total" => TensorRef::from_array_view(([1], &[seconds][..]))?,
            "local_add_cond" => TensorRef::from_array_view(([1, CHANNELS + 1, length], local))?,
        ])
        .context("running SA3 denoiser")?;
    let (shape, velocity) = outputs
        .get("velocity")
        .context("missing SA3 velocity output")?
        .try_extract_tensor::<f32>()?;
    ensure!(
        **shape == [1, 256, i64::try_from(length)?],
        "unexpected SA3 velocity shape: {shape}"
    );
    Ok(velocity.to_vec())
}

fn decode(decoder: &mut Session, x: &[f32], length: usize, frames: usize) -> Result<Vec<[f32; 2]>> {
    let latent: Vec<_> = x.iter().copied().map(f16::from_f32).collect();
    let result = decoder.run(ort::inputs![
        "latent" => TensorRef::from_array_view(([1, CHANNELS, length], &latent[..]))?,
    ])?;
    let (shape, pcm) = result
        .get("pcm")
        .context("missing SAME-L PCM output")?
        .try_extract_tensor::<i32>()?;
    ensure!(
        shape.len() == 3 && shape[0] == 1 && shape[2] == 2 && pcm.len() >= frames * 2,
        "unexpected SAME-L PCM shape: {shape}"
    );
    Ok(pcm.as_chunks::<2>().0[..frames]
        .iter()
        .map(|lr| lr.map(|v| v as f32 / 32767.0))
        .collect())
}

#[test]
#[ignore = "requires ONNX Runtime with CUDA and FF_TEST_SA3_TOKENIZER"]
fn broken_model_does_not_fall_back() {
    let tokenizer = std::path::PathBuf::from(env::var_os("FF_TEST_SA3_TOKENIZER").unwrap());
    let assets = Assets {
        encoder: tokenizer.with_extension("missing.onnx"),
        tokenizer,
        dit: std::path::PathBuf::new(),
        decoder: std::path::PathBuf::new(),
    };
    let request = Request {
        prompt: "test",
        seconds: 1.0,
        seed: 0,
        negative_prompt: None,
        cfg: None,
    };
    let reject = &mut |event: Progress<'_>| panic!("unexpected progress: {event:?}");
    let error = generate(runtime().unwrap(), &assets, &request, 1.0, reject).unwrap_err();
    assert!(format!("{error:#}").contains("does not exist"));
}
