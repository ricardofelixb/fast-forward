//! One-time installation of the Komplete Kontrol udev rule.

use std::{
    fs,
    io::{self, ErrorKind, Write},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Stdio},
};

/// Rule installed by setup or printed for hosts without polkit.
pub const RULE: &str = include_str!("../udev/70-fast-forward-komplete-kontrol.rules");
/// Name of the installed udev rule.
pub const RULE_NAME: &str = "70-fast-forward-komplete-kontrol.rules";

const APPLY: &str = r#"install -m 0644 "$1" "$2" && udevadm control --reload-rules && udevadm trigger --subsystem-match=hidraw"#;

/// Host paths used by the setup operation.
#[derive(Debug)]
pub struct Setup {
    /// Directory where udev reads locally installed rules.
    pub rules_dir: PathBuf,
    /// Privilege helper executable.
    pub pkexec: PathBuf,
}

impl Setup {
    /// Use the system rules directory and find pkexec on PATH.
    pub fn system() -> Self {
        Self {
            rules_dir: PathBuf::from("/etc/udev/rules.d"),
            pkexec: PathBuf::from("pkexec"),
        }
    }

    /// Full path to the installed rule.
    pub fn rule_path(&self) -> PathBuf {
        self.rules_dir.join(RULE_NAME)
    }

    /// Whether the on-disk rule matches the one shipped by Fast Forward.
    pub fn rule_installed(&self) -> bool {
        fs::read(self.rule_path()).is_ok_and(|contents| contents == RULE.as_bytes())
    }
}

/// Whether setup wrote anything to the host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Installed {
    /// The correct rule was already present.
    Already,
    /// The rule was installed and reloaded.
    Changed,
}

/// Why setup could not install the rule.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    /// No pkexec executable could be found.
    #[error("pkexec was not found.")]
    PkexecMissing,
    /// pkexec did not obtain authorization.
    #[error("Controller setup was cancelled.")]
    Cancelled,
    /// The temporary rule could not be written.
    #[error("Could not stage the udev rule: {0}")]
    Stage(#[source] io::Error),
    /// The privileged command failed.
    #[error("Controller setup failed: {0}")]
    Failed(String),
}

impl SetupError {
    /// Stable error code for command clients.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::PkexecMissing => "pkexec_missing",
            Self::Cancelled => "setup_cancelled",
            Self::Stage(_) | Self::Failed(_) => "setup_failed",
        }
    }
}

/// Install the rule if needed, then reload udev and trigger hidraw once.
///
/// # Errors
/// Returns an error if staging the rule fails or the helper does not install and reload it.
pub fn install(setup: &Setup) -> Result<Installed, SetupError> {
    if setup.rule_installed() {
        return Ok(Installed::Already);
    }

    // Keep the readable rule in a private directory until the helper exits.
    let temp = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .map_err(SetupError::Stage)?;
    let path = temp.path().join(RULE_NAME);
    {
        let mut file = fs::File::create_new(&path).map_err(SetupError::Stage)?;
        file.write_all(RULE.as_bytes()).map_err(SetupError::Stage)?;
        file.set_permissions(fs::Permissions::from_mode(0o644))
            .map_err(SetupError::Stage)?;
    }

    let output = Command::new(&setup.pkexec)
        .args(["/bin/sh", "-c", APPLY, "sh"])
        .arg(&path)
        .arg(setup.rule_path())
        .stdin(Stdio::inherit())
        .output()
        .map_err(|error| match error.kind() {
            ErrorKind::NotFound => SetupError::PkexecMissing,
            _ => SetupError::Failed(format!("could not run pkexec: {error}")),
        })?;
    match output.status.code() {
        Some(0) => Ok(Installed::Changed),
        Some(126 | 127) => Err(SetupError::Cancelled),
        _ => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let message = stderr.trim();
            Err(SetupError::Failed(if message.is_empty() {
                format!("pkexec returned {}", output.status)
            } else {
                message.into()
            }))
        }
    }
}
