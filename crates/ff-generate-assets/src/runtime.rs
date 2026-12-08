//! Install only the native libraries and notices needed from pinned archives.

use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use flate2::read::GzDecoder;

use crate::{Download, ModelFile, cache};

pub(super) struct Member(pub(super) &'static str, pub(super) &'static str);

pub(super) struct Package {
    pub(super) url: &'static str,
    pub(super) archive: ModelFile,
    pub(super) members: &'static [Member],
}

macro_rules! ort_package {
    ($name:literal, $bytes:literal, $sha:literal, $($lib:literal),+) => {
        Package {
            url: concat!(
                "https://github.com/microsoft/onnxruntime/releases/download/v1.32.0/",
                $name,
                ".tgz"
            ),
            archive: ModelFile {
                path: concat!($name, ".tgz"),
                bytes: $bytes,
                sha256: $sha,
            },
            members: &[
                $(Member(concat!($name, "/lib/", $lib), $lib),)+
                Member(concat!($name, "/LICENSE"), "LICENSE"),
                Member(
                    concat!($name, "/ThirdPartyNotices.txt"),
                    "ThirdPartyNotices.txt",
                ),
            ],
        }
    };
}

macro_rules! wheel {
    ($name:literal, $tag:literal, $prefix:literal, $bytes:literal, $sha:literal, $dir:literal, $($lib:literal),+) => {
        Package {
            url: concat!("https://files.pythonhosted.org/packages/", $prefix, "/", $name, "-py3-none-", $tag, "_x86_64.whl"),
            archive: ModelFile { path: concat!($name, "-py3-none-", $tag, "_x86_64.whl"), bytes: $bytes, sha256: $sha },
            members: &[
                $(Member(concat!($dir, $lib), $lib),)+
                Member(concat!($name, ".dist-info/licenses/License.txt"), "LICENSE"),
            ],
        }
    };
}

const ORT_LICENSE: &str = include_str!("../vendor/license-onnxruntime.txt");
const NVIDIA_LICENSE: &str = "NVIDIA CUDA Toolkit license: https://docs.nvidia.com/cuda/archive/13.0.2/eula/index.html\nNVIDIA cuDNN license: https://docs.nvidia.com/cudnn/reference/eula/\nThe exact licenses are saved with the downloaded packages.";
const CORE: &str = "libonnxruntime.so.1.32.0";
static CPU: Package = ort_package!(
    "onnxruntime-linux-x64-1.32.0",
    13_425_244,
    "bb169b7e374731730d2ae406fb39de7be4b315f413a9132efe896261c31bb503",
    "libonnxruntime.so.1.32.0"
);
static GPU: Package = ort_package!(
    "onnxruntime-linux-x64-gpu_cuda13-1.32.0",
    245_630_872,
    "f7f4bdaa2db5edd0652e9c205f2cba18317f74af3bf2fdeefa34b5af160f10f0",
    "libonnxruntime.so.1.32.0",
    "libonnxruntime_providers_shared.so",
    "libonnxruntime_providers_cuda.so"
);
// Preload cuBLASLt before cuBLAS. cuDNN loads its components from its own directory.
static CUDA: [Package; 4] = [
    wheel!(
        "nvidia_cuda_runtime-13.0.96",
        "manylinux2014_x86_64.manylinux_2_17",
        "2e/24/d1558f3b68b1d26e706813b1d10aa1d785e4698c425af8db8edc3dced472",
        2_243_632,
        "7f82250d7782aa23b6cfe765ecc7db554bd3c2870c43f3d1821f1d18aebf0548",
        "nvidia/cu13/lib/",
        "libcudart.so.13"
    ),
    wheel!(
        "nvidia_cublas-13.0.2.14",
        "manylinux_2_27",
        "28/d4/30e630055d8e0f7058cc0d39e562c965d692f4735537d3f02f45d579a280",
        420_882_912,
        "0cf238ffdbe46c00cb9aa98e7bca745c223a5ca5a53e686ac8b3e5a08fe80d6c",
        "nvidia/cu13/lib/",
        "libcublasLt.so.13",
        "libcublas.so.13"
    ),
    wheel!(
        "nvidia_curand-10.4.0.35",
        "manylinux_2_27",
        "a5/9f/be0a41ca4a4917abf5cb9ae0daff1a6060cc5de950aec0396de9f3b52bc5",
        59_544_258,
        "1aee33a5da6e1db083fe2b90082def8915f30f3248d5896bcec36a579d941bfc",
        "nvidia/cu13/lib/",
        "libcurand.so.10"
    ),
    wheel!(
        "nvidia_cudnn_cu13-9.13.0.50",
        "manylinux_2_27",
        "cf/68/2712854561170b2a81bea7b6b35cc1ae264d9794c0c218986e5c685d45f7",
        348_571_624,
        "2150b4850725d30653ec3e365f0732e3e2e3eb8633cf3bd2d3117628dea8b4f9",
        "nvidia/cudnn/lib/",
        "libcudnn.so.9",
        "libcudnn_graph.so.9",
        "libcudnn_ops.so.9",
        "libcudnn_adv.so.9",
        "libcudnn_cnn.so.9",
        "libcudnn_engines_precompiled.so.9",
        "libcudnn_engines_runtime_compiled.so.9",
        "libcudnn_heuristic.so.9"
    ),
];

/// Verify or install the pinned Linux x86-64 CPU runtime.
///
/// # Errors
/// Returns an error if download, verification, extraction, or cache I/O fails.
pub fn prepare_cpu(progress: &mut impl FnMut(Download)) -> Result<PathBuf> {
    Ok(prepare_package(&CPU, &mut Some(ORT_LICENSE), progress)?.join(CORE))
}

/// Verify or install the pinned Linux x86-64 GPU runtime.
///
/// # Errors
/// Returns an error if download, verification, extraction, or cache I/O fails.
pub fn prepare_gpu(progress: &mut impl FnMut(Download)) -> Result<PathBuf> {
    Ok(prepare_package(&GPU, &mut Some(ORT_LICENSE), progress)?.join(CORE))
}

/// Verify or install the NVIDIA dependencies, returning paths in preload order.
///
/// # Errors
/// Returns an error if download, verification, extraction, or cache I/O fails.
pub fn prepare_cuda(progress: &mut impl FnMut(Download)) -> Result<Vec<PathBuf>> {
    let mut notice = Some(NVIDIA_LICENSE);
    let mut dependencies = Vec::new();
    for package in &CUDA {
        let dir = prepare_package(package, &mut notice, progress)?;
        dependencies.extend(
            package
                .members
                .iter()
                .take_while(|m| m.1 != "LICENSE")
                .filter(|m| !m.1.starts_with("libcudnn_"))
                .map(|m| dir.join(m.1)),
        );
    }
    Ok(dependencies)
}

fn prepare_package(
    package: &'static Package,
    notice: &mut Option<&'static str>,
    progress: &mut impl FnMut(Download),
) -> Result<PathBuf> {
    install(&cache::root()?.join("runtimes"), package, |path| {
        if let Some(license) = notice.take() {
            progress(Download::License(license));
        }
        cache::download(
            &cache::download_agent(std::time::Duration::from_secs(60)),
            package.url,
            path,
            &package.archive,
            progress,
        )
    })
    .with_context(|| format!("preparing {}", package.archive.path))
}

pub(super) fn install(
    root: &Path,
    package: &Package,
    fetch: impl FnOnce(&Path) -> Result<()>,
) -> Result<PathBuf> {
    let dir = root.join(package.archive.path);
    let _lock = cache::lock(&dir)?;
    let installed = dir.join("installed");
    if fs::read_to_string(installed.join(".verified"))
        .is_ok_and(|sha| sha == package.archive.sha256)
        && package
            .members
            .iter()
            .all(|m| present(&installed.join(m.1)))
    {
        return Ok(installed);
    }

    let temp = tempfile::tempdir_in(&dir)?;
    let archive = temp.path().join("archive");
    fetch(&archive)?;
    let staged = temp.path().join("install");
    fs::create_dir(&staged)?;
    unpack(package, File::open(archive)?, &staged)?;
    fs::write(staged.join(".verified"), package.archive.sha256)?;
    if installed.exists() {
        fs::remove_dir_all(&installed)?;
    }
    fs::rename(staged, &installed)?;
    Ok(installed)
}

#[expect(
    clippy::filetype_is_file,
    reason = "only regular installed files are valid"
)]
fn present(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file() && m.len() != 0)
}

fn unpack(package: &Package, archive: File, dir: &Path) -> Result<()> {
    if Path::new(package.archive.path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("whl"))
    {
        let mut zip = zip::ZipArchive::new(archive)?;
        for Member(source, name) in package.members {
            let mut entry = zip.by_name(source)?;
            ensure!(entry.is_file(), "invalid wheel member {source}");
            extract(&mut entry, &dir.join(name))?;
        }
    } else {
        let mut tar = tar::Archive::new(GzDecoder::new(archive));
        for entry in tar.entries()? {
            let mut entry = entry?;
            let path = entry.path()?;
            if let Some(Member(_, name)) = package.members.iter().find(|m| path == Path::new(m.0)) {
                ensure!(
                    entry.header().entry_type().is_file(),
                    "invalid tar member {name}"
                );
                extract(&mut entry, &dir.join(name))?;
            }
        }
    }
    ensure!(
        package.members.iter().all(|m| present(&dir.join(m.1))),
        "archive missing required files"
    );
    Ok(())
}

fn extract(entry: &mut impl Read, path: &Path) -> Result<()> {
    let mut file = File::create_new(path)?;
    io::copy(entry, &mut file)?;
    file.sync_all()?;
    Ok(())
}
