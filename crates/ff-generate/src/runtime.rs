//! Select and load the native ONNX Runtime for generation.

use std::{env, ffi::OsStr, sync::Arc};

use anyhow::{Context, Result};
use once_cell::sync::OnceCell;
use ort::{environment::Environment, util::preload_dylib};

use crate::{Download, Progress};

#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq, Eq)]
enum Source<'a> {
    Override(&'a OsStr),
    System,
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
        return Source::System;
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

pub(super) struct Runtime {
    pub(super) env: Environment,
    pub(super) cuda: bool,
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
        let mut download = |event| progress(Progress::Download(event));
        let path = match source {
            Source::Override(path) => path.into(),
            Source::Cpu => ff_generate_assets::prepare_cpu(&mut download)?,
            Source::Cuda => ff_generate_assets::prepare_gpu(&mut download)?,
            Source::System => {
                use env::consts::{DLL_PREFIX, DLL_SUFFIX};
                format!("{DLL_PREFIX}onnxruntime{DLL_SUFFIX}").into()
            }
        };
        let env = ort::init_from(&path)
            .context("loading ONNX Runtime")?
            .with_name("fast-forward")
            .with_telemetry(false)
            .with_logger(Arc::new(|_, _, _, _, _| {}))
            .build()?;
        let cuda = match source {
            Source::Cuda => match preload_cuda(&mut download) {
                Ok(()) => true,
                Err(error) => {
                    progress(Progress::CpuFallback(&error));
                    false
                }
            },
            Source::Override(_) | Source::System => true,
            Source::Cpu => false,
        };
        Ok(Runtime { env, cuda })
    })
}

fn preload_cuda(progress: &mut impl FnMut(Download)) -> Result<()> {
    for library in ff_generate_assets::prepare_cuda(progress)? {
        preload_dylib(&library).with_context(|| format!("loading {}", library.display()))?;
    }
    Ok(())
}
