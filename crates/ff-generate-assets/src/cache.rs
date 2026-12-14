//! Downloads are staged beside their final path and published only after verification.

use std::{
    env,
    fs::{self, File},
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::{Download, Model, ModelFile};

#[cfg(test)]
mod tests;

pub(super) fn root() -> Result<PathBuf> {
    env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::home_dir().map(|home| home.join(".cache")))
        .map(|base| base.join("fast-forward"))
        .context("cannot locate the Fast Forward cache")
}

pub(super) fn lock(dir: &Path) -> Result<File> {
    fs::create_dir_all(dir)?;
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(".lock"))?;
    lock.lock()?;
    Ok(lock)
}

pub(super) fn download(
    agent: &ureq::Agent,
    url: &str,
    path: &Path,
    file: &'static ModelFile,
    progress: &mut impl FnMut(Download),
) -> Result<()> {
    let mut response = agent
        .get(url)
        .call()
        .with_context(|| format!("downloading {}", file.path))?;
    write_verified(path, file, response.body_mut().as_reader(), |bytes| {
        progress(Download::Bytes(file, bytes));
    })
    .with_context(|| format!("caching {}", file.path))
}

pub(super) fn prepare(
    model: &Model,
    progress: &mut impl FnMut(Download),
) -> Result<(PathBuf, File)> {
    let dir = crate::models_dir()?
        .path
        .join(model.id)
        .join(model.revision);
    let lock = lock(&dir)?;
    let agent = download_agent(Duration::from_secs(60));
    let mut announced = false;
    for file in model.files {
        let path = dir.join(file.path);
        if verified_file(&path, file).with_context(|| format!("checking {}", file.path))? {
            continue;
        }
        if !announced {
            progress(Download::License(model.license));
            announced = true;
        }
        let url = format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            model.repository, model.revision, file.path
        );
        download(&agent, &url, &path, file, progress)?;
    }
    Ok((dir, lock))
}

pub(super) fn download_agent(response_timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(response_timeout))
        .timeout_per_read(Some(response_timeout))
        .build()
        .into()
}

fn verified_file(path: &Path, asset: &ModelFile) -> Result<bool> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err.into()),
    };
    let metadata = file.metadata()?;
    if metadata.len() != asset.bytes {
        return Ok(false);
    }
    // Reuse verification only for the same pin, size and modification time.
    let stamp = verification_stamp(&metadata, asset);
    if let Some(stamp) = &stamp
        && fs::read(path.with_added_extension("verified"))
            .is_ok_and(|bytes| bytes == stamp.as_bytes())
    {
        return Ok(true);
    }
    let mut hash = Sha256::new();
    let bytes = io::copy(&mut file, &mut hash)?;
    if bytes != asset.bytes || format!("{:x}", hash.finalize()) != asset.sha256 {
        return Ok(false);
    }
    if let Some(stamp) = stamp {
        if verification_stamp(&file.metadata()?, asset).as_deref() != Some(&stamp) {
            return Ok(false);
        }
        write_marker(path, &stamp)?;
    }
    Ok(true)
}

fn verification_stamp(metadata: &fs::Metadata, asset: &ModelFile) -> Option<String> {
    let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(format!(
        "{} {} {}\n",
        asset.sha256,
        metadata.len(),
        modified.as_nanos()
    ))
}

fn write_marker(path: &Path, stamp: &str) -> Result<()> {
    let parent = path.parent().context("model path has no parent")?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(stamp.as_bytes())?;
    temp.persist(path.with_added_extension("verified"))?;
    Ok(())
}

fn write_verified(
    path: &Path,
    asset: &ModelFile,
    mut source: impl Read,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let parent = path.parent().context("asset path has no parent")?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    let mut total = 0;
    progress(0);
    loop {
        let count = match source.read(&mut buffer) {
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            result => result?,
        };
        if count == 0 {
            break;
        }
        total += count as u64;
        ensure!(total <= asset.bytes, "download exceeded expected size");
        temp.write_all(&buffer[..count])?;
        hash.update(&buffer[..count]);
        progress(total);
    }
    ensure!(
        total == asset.bytes && format!("{:x}", hash.finalize()) == asset.sha256,
        "asset failed size or SHA-256 verification"
    );
    temp.as_file().sync_all()?;
    let stamp = verification_stamp(&temp.persist(path)?.metadata()?, asset);
    if let Some(stamp) = stamp {
        write_marker(path, &stamp)?;
    }
    Ok(())
}
