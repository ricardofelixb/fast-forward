use std::{
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf, absolute},
    process::{Command as Process, Stdio},
};

use anyhow::{Context, Result, bail};
use ff_core::Command;
use ff_engine::RequestError;
use serde::Serialize;
use serde_json::{Value, json};

use crate::output;

// Bundle the same sources used by the converter's standalone Python tests.
const MODULES: &[(&str, &str)] = &[
    ("als2ffp.py", include_str!("../../../../tools/als2ffp.py")),
    (
        "als2ffp_automation.py",
        include_str!("../../../../tools/als2ffp_automation.py"),
    ),
    (
        "als2ffp_calibration.py",
        include_str!("../../../../tools/als2ffp_calibration.py"),
    ),
    (
        "als2ffp_envelope.py",
        include_str!("../../../../tools/als2ffp_envelope.py"),
    ),
    (
        "als2ffp_mix.py",
        include_str!("../../../../tools/als2ffp_mix.py"),
    ),
];

const PYTHON_TOO_OLD: i32 = 78;
const BOOTSTRAP: &str = r"
import sys
if sys.version_info < (3, 10):
    sys.exit(78)
sys.path.insert(0, sys.argv.pop(1))
import als2ffp
sys.exit(als2ffp.main())
";

pub(super) fn run(command: Command, project: Option<&Path>, json: bool) -> Result<()> {
    let Command::ImportAbleton {
        set,
        out,
        name,
        project_dir,
        search_dirs,
        patch_map,
        automation_map,
    } = command
    else {
        unreachable!("the CLI routes only import ableton here");
    };
    if project.is_some() {
        bail!("import ableton creates a new project; omit -p and use --out");
    }
    let set = absolute(&set)?;
    let name = name
        .as_deref()
        .or_else(|| set.file_stem()?.to_str())
        .context("choose an output basename with --name")?;
    if matches!(name, "" | "." | "..")
        || name.chars().any(char::is_control)
        || name.contains(['/', '\\'])
    {
        bail!("--name must be a single filename component without control characters");
    }
    let project_dir = project_dir.as_deref().map(absolute).transpose()?;
    let project_dir = project_dir
        .as_deref()
        .or_else(|| set.parent())
        .context("pass the Live project root with --project-dir")?;
    let out = Path::new(&out);
    let _reservation = OutputReservation::acquire(out, name)?;
    let project = out.join(format!("{name}.ffp"));
    let manifest = out.join(format!("{name}.manifest.json"));
    for path in [&project, &manifest] {
        match path.symlink_metadata() {
            Ok(_) => bail!(
                "output {} already exists; choose a new --name or --out",
                path.display()
            ),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("cannot inspect the output directory"),
        }
    }

    let stage = tempfile::tempdir().context("cannot stage the embedded Live importer")?;
    for (name, source) in MODULES {
        fs::write(stage.path().join(name), source)
            .context("cannot stage the embedded Live importer")?;
    }
    // Only the interpreter's standard library and the private modules can be imported.
    // Keep the caller's cwd for paths and its PATH for Python and the audio tools.
    let mut python = Process::new("python3");
    python
        .args(["-I", "-S", "-B", "-c", BOOTSTRAP])
        .arg(stage.path());
    for (flag, file) in [
        ("--patch-map", patch_map),
        ("--automation-map", automation_map),
    ] {
        if let Some(file) = file {
            python.arg(flag).arg(absolute(file)?);
        }
    }
    python
        .arg("--")
        .args([&set, project_dir, &absolute(out)?])
        .arg(name)
        .args(
            search_dirs
                .iter()
                .flatten()
                .map(absolute)
                .collect::<std::io::Result<Vec<_>>>()?,
        );
    let loss = convert(&mut python, &project, &manifest)?;
    output::ableton_imported(&project, &manifest, &loss, json)
}

// The converter publishes the project and manifest separately. Reserve the basename
// atomically so another CLI import cannot claim one while the first prepares the other.
struct OutputReservation(PathBuf);

impl OutputReservation {
    fn acquire(out: &Path, name: &str) -> Result<Self> {
        fs::create_dir_all(out).context("cannot create the Live import output directory")?;
        let path = out.join(format!(".{name}.ff-lock"));
        match fs::create_dir(&path) {
            Ok(()) => Ok(Self(path)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => bail!(
                "output name {name:?} is reserved by another import or an interrupted import; wait or choose a new --name or --out"
            ),
            Err(error) => Err(error).context("cannot reserve the Live import output name"),
        }
    }
}

impl Drop for OutputReservation {
    fn drop(&mut self) {
        drop(fs::remove_dir(&self.0));
    }
}

fn convert(python: &mut Process, project: &Path, manifest: &Path) -> Result<Loss> {
    let status = python
        .env(
            "FAST_FORWARD",
            env::current_exe().context("cannot locate the running Fast Forward executable")?,
        )
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("cannot run python3; install Python 3.10 or later on PATH")?;
    if status.code() == Some(PYTHON_TOO_OLD) {
        bail!("python3 must be Python 3.10 or later");
    }
    if !status.success() {
        if manifest.is_file() {
            return Err(RequestError {
                code: "ableton_import_failed".into(),
                message: format!("Live conversion failed; see {} for details. Choose a fresh output for a retry.", manifest.display()),
                hint: "Read the manifest's issues. Check the Live version, maps and required audio tools.".into(),
                details: Some(json!({"manifest": manifest})),
            }.into());
        }
        bail!(
            "Live conversion failed without a manifest; check Python, the output directory permissions and whether the output name is already in use"
        );
    }
    let report: Value = serde_json::from_reader(
        fs::File::open(manifest).context("the Live importer did not write a manifest")?,
    )
    .context("cannot read the Live conversion manifest")?;
    if report["status"] != "converted" || !project.is_file() {
        bail!(
            "the Live importer did not finish writing the project; see {}",
            manifest.display()
        );
    }
    Ok(Loss::from_report(&report))
}

#[derive(Default, Serialize)]
pub(crate) struct Loss {
    pub missing_media: usize,
    pub ambiguous_media: usize,
    pub silent_instruments: usize,
    pub dropped_items: usize,
    pub unsupported_items: usize,
    pub unmapped_envelopes: u64,
    pub approximate_automation_lanes: usize,
    pub unsupported_mix_effects: usize,
    pub approximate_mix_effects: usize,
}

impl Loss {
    fn from_report(report: &Value) -> Self {
        let automation = &report["automation"];
        let mut loss = Self {
            unmapped_envelopes: automation["counts"]["unmapped_envelopes"]
                .as_u64()
                .unwrap_or_default(),
            approximate_automation_lanes: automation["lanes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|lane| {
                    lane["approximations"]
                        .as_array()
                        .is_some_and(|items| !items.is_empty())
                })
                .count(),
            ..Self::default()
        };
        for issue in report["issues"].as_array().into_iter().flatten() {
            match issue["category"].as_str() {
                Some("missing") => loss.missing_media += 1,
                Some("ambiguous") => loss.ambiguous_media += 1,
                Some("dropped") => loss.dropped_items += 1,
                // Static fader/group approximations are reported outside mix_effects.
                Some("approximation") => loss.approximate_mix_effects += 1,
                Some("unsupported")
                    if issue["detail"] == "unassigned instrument; notes use a silent patch" =>
                {
                    loss.silent_instruments += 1;
                }
                Some("unsupported") => loss.unsupported_items += 1,
                _ => (),
            }
        }
        for item in report["mix_effects"]["diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
        {
            match item["category"].as_str() {
                Some("approximation") => loss.approximate_mix_effects += 1,
                Some("unsupported_fx" | "unsupported_routing" | "unmapped_send") => {
                    loss.unsupported_mix_effects += 1;
                }
                _ => (),
            }
        }
        loss
    }
}
