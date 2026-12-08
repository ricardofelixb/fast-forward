//! Select and load the native ONNX Runtime for generation.

use std::{env, ffi::OsStr, fmt, sync::Arc};

use anyhow::{Context, Result};
use once_cell::sync::OnceCell;
use ort::{
    environment::{Environment, EnvironmentBuilder},
    util::preload_dylib,
};

use crate::Progress;

#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq, Eq)]
enum Source<'a> {
    Override(&'a OsStr),
    Unsupported,
    Cpu,
    Cuda,
}

fn select<'a>(
    os: &str,
    arch: &str,
    override_path: Option<&'a OsStr>,
    visibility: Option<&OsStr>,
    driver_present: impl FnOnce() -> bool,
) -> Source<'a> {
    if let Some(path) = override_path.filter(|p| !p.is_empty()) {
        return Source::Override(path);
    }
    if (os, arch) != ("linux", "x86_64") {
        return Source::Unsupported;
    }
    let hidden = visibility
        .and_then(OsStr::to_str)
        .is_some_and(|list| matches!(list.split(',').next().map(str::trim), Some("" | "-1")));
    if !hidden && driver_present() {
        Source::Cuda
    } else {
        Source::Cpu
    }
}

#[derive(Clone, Copy)]
pub(super) enum Cuda {
    Override,
    Bundled,
}

pub(super) struct Runtime {
    pub(super) env: Environment,
    pub(super) cuda: Option<Cuda>,
}

#[derive(Debug)]
pub(super) struct CpuRequired;

impl fmt::Display for CpuRequired {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bundled CUDA runtime could not initialize")
    }
}

pub(super) fn get(progress: &mut impl FnMut(Progress<'_>)) -> Result<&'static Runtime> {
    static RUNTIME: OnceCell<Runtime> = OnceCell::new();
    RUNTIME.get_or_try_init(|| {
        let override_path = env::var_os("ORT_DYLIB_PATH");
        let visibility = env::var_os("CUDA_VISIBLE_DEVICES");
        let source = select(
            env::consts::OS,
            env::consts::ARCH,
            override_path.as_deref(),
            visibility.as_deref(),
            || preload_dylib("libcuda.so.1").is_ok(),
        );
        let (builder, cuda) = match source {
            Source::Override(path) => (ort::init_from(path).context("loading ONNX Runtime override")?, Some(Cuda::Override)),
            Source::Cpu | Source::Cuda => bundled(source == Source::Cuda, progress)?,
            Source::Unsupported => anyhow::bail!("bundled ONNX Runtime is only available on Linux x86-64; use ORT_DYLIB_PATH to override"),
        };
        let env = builder.with_name("fast-forward")
            .with_telemetry(false)
            .with_logger(Arc::new(|_, _, _, _, _| {}))
            .build().map_err(anyhow::Error::from);
        let env = if matches!(cuda, Some(Cuda::Bundled)) { env.context(CpuRequired)? } else { env? };
        Ok(Runtime { env, cuda })
    })
}

fn bundled(
    use_cuda: bool,
    progress: &mut impl FnMut(Progress<'_>),
) -> Result<(EnvironmentBuilder, Option<Cuda>)> {
    let cpu = ff_generate_assets::prepare_cpu(&mut |event| progress(Progress::Download(event)))?;
    if use_cuda {
        let gpu = (|| -> Result<_> {
            let (core, dependencies) =
                ff_generate_assets::prepare_cuda(&mut |event| progress(Progress::Download(event)))?;
            for library in dependencies {
                preload_dylib(&library)
                    .with_context(|| format!("loading {}", library.display()))?;
            }
            ort::init_from(core).context("loading CUDA ONNX Runtime")
        })();
        match gpu {
            Ok(builder) => return Ok((builder, Some(Cuda::Bundled))),
            Err(error) => progress(Progress::CpuFallback(&error)),
        }
    }
    Ok((
        ort::init_from(cpu).context("loading CPU ONNX Runtime")?,
        None,
    ))
}
