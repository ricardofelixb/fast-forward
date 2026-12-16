use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{
        fs::{MetadataExt, PermissionsExt},
        process::CommandExt,
    },
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};

pub(crate) const WORKER: &str = "--internal-listen-lease";
const LEASE: Duration = Duration::from_mins(15);

pub(super) struct Lease {
    child: Child,
    control: Option<ChildStdin>,
    reply: BufReader<ChildStdout>,
    published: bool,
}

impl Lease {
    pub(super) fn claim(out: &mut String) -> Result<Self> {
        let mut child = Command::new(env::current_exe()?)
            .arg(WORKER)
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut lease = Self {
            control: child.stdin.take(),
            reply: BufReader::new(child.stdout.take().expect("piped lease output")),
            child,
            published: false,
        };
        let mut line = String::new();
        lease.reply.read_line(&mut line)?;
        *out = serde_json::from_str(&line).with_context(|| {
            format!(
                "could not create a private WAV in {}",
                env::temp_dir().display()
            )
        })?;
        Ok(lease)
    }

    pub(super) fn publish(&mut self, print: impl FnOnce() -> Result<()>) -> Result<()> {
        let pipe = self.control.as_mut().expect("lease owns the control pipe");
        pipe.write_all(b"+")?;
        let mut ready = [0];
        self.reply.read_exact(&mut ready)?;
        ensure!(&ready == b"+", "could not start the temporary WAV expiry");
        print()?;
        pipe.write_all(b"+")?;
        self.published = true;
        Ok(())
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        drop(self.control.take());
        if !self.published {
            drop(self.child.wait());
        }
    }
}

pub(crate) fn worker() -> Result<()> {
    let dir = tempfile::Builder::new()
        .prefix("fast-forward-listen-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let path = std::path::absolute(dir.path())?;
    let _private_dir = dir.keep();
    let dir = path;
    let file = dir.join("passage.wav");
    let stdout = io::stdout();
    let mut reply = stdout.lock();
    let mut control = io::stdin().lock();
    let mut go = [0];
    let result = (|| -> Result<()> {
        serde_json::to_writer(&mut reply, &file)?;
        reply.write_all(b"\n")?;
        reply.flush()?;
        if control.read_exact(&mut go).is_err() {
            // The client may have exited during live rendering. Wait for publication
            // or remove the empty directory so the server cannot publish afterward.
            discard_unpublished(&dir, &file);
            return Ok(());
        }
        // Pin the inode before exposing the path. An export at a reused name is not ours.
        let wav = fs::File::open(&file)?;
        let identity = wav.metadata()?;
        reply.write_all(b"+")?;
        reply.flush()?;
        if control.read_exact(&mut go).is_ok() {
            wait_for_expiry(&file, &identity, LEASE);
        } else {
            remove_original(&file, &identity);
        }
        Ok(())
    })();
    // On a failed query the no-clobber atomic writer never publishes a WAV.
    // Remove only the empty directory, never any other files added by a user.
    drop(fs::remove_dir(dir));
    result
}

fn discard_unpublished(dir: &Path, file: &Path) {
    let until = Instant::now() + LEASE;
    loop {
        if let Ok(wav) = fs::File::open(file) {
            if let Ok(identity) = wav.metadata() {
                remove_original(file, &identity);
            }
            break;
        }
        match fs::remove_dir(dir) {
            Err(error)
                if error.kind() == io::ErrorKind::DirectoryNotEmpty && Instant::now() < until =>
            {
                thread::sleep(Duration::from_millis(50));
            }
            _ => break,
        }
    }
}

fn is_original(file: &Path, identity: &fs::Metadata) -> bool {
    fs::symlink_metadata(file).is_ok_and(|meta| {
        meta.is_file() && meta.dev() == identity.dev() && meta.ino() == identity.ino()
    })
}

fn remove_original(file: &Path, identity: &fs::Metadata) {
    if is_original(file, identity) {
        drop(fs::remove_file(file));
    }
}

fn wait_for_expiry(file: &Path, identity: &fs::Metadata, lease: Duration) {
    let end = Instant::now() + lease;
    while is_original(file, identity) {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            remove_original(file, identity);
            break;
        }
        thread::sleep(left.min(Duration::from_secs(1)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_removes_only_the_original_wav() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("passage.wav");
        fs::write(&file, b"original WAV").unwrap();
        let opened = fs::File::open(&file).unwrap();
        let identity = opened.metadata().unwrap();
        let lease = Duration::from_millis(10);
        let start = Instant::now();
        wait_for_expiry(&file, &identity, lease);
        assert!(start.elapsed() >= lease);
        assert!(!file.exists());
        fs::write(&file, b"user export").unwrap();
        wait_for_expiry(&file, &identity, Duration::ZERO);
        assert_eq!(fs::read(&file).unwrap(), b"user export");
    }
}
