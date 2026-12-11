use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use ff_core::write_atomic;
use ff_ui::APP_ID;

use crate::output;

const ICON: &str = include_str!("../assets/fast-forward.svg");
const MIME_TYPE: &str = "application/x-fast-forward-project";

struct Entry {
    data: PathBuf,
    desktop: PathBuf,
    icon: PathBuf,
    mime: PathBuf,
}

impl Entry {
    fn for_user() -> Result<Self> {
        let data = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| {
                env::home_dir()
                    .filter(|home| home.is_absolute())
                    .map(|home| home.join(".local/share"))
            })
            .context("could not find the user data directory; set XDG_DATA_HOME or HOME")?;
        Ok(Self {
            desktop: data.join("applications").join(format!("{APP_ID}.desktop")),
            icon: data
                .join("icons/hicolor/scalable/apps")
                .join(format!("{APP_ID}.svg")),
            mime: data.join("mime/packages").join(format!("{APP_ID}.xml")),
            data,
        })
    }

    fn refresh_caches(&self) -> Result<Vec<&'static str>> {
        let mut missing = Vec::new();
        for (tool, dir) in [
            ("update-mime-database", self.data.join("mime")),
            ("update-desktop-database", self.data.join("applications")),
        ] {
            if !dir.try_exists()? {
                continue;
            }
            let result = match Command::new(tool).arg(&dir).output() {
                Ok(result) => result,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    missing.push(tool);
                    continue;
                }
                Err(error) => return Err(error).with_context(|| format!("could not run {tool}")),
            };
            ensure!(
                result.status.success(),
                "{tool} failed for {}: {} {}",
                dir.display(),
                result.status,
                String::from_utf8_lossy(&result.stderr).trim(),
            );
        }
        Ok(missing)
    }
}

pub(crate) fn install(json: bool) -> Result<()> {
    let entry = Entry::for_user()?;
    let exe = env::current_exe()?.canonicalize()?;
    let exe = exe
        .to_str()
        .context("the Fast Forward binary path must be UTF-8")?;
    ensure!(
        !exe.contains(['\r', '\n']),
        "the Fast Forward binary path contains a line break"
    );
    let desktop = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Fast Forward\n\
         Comment=The AI+Human DAW\n\
         Exec={} open %f\n\
         TryExec={}\n\
         Icon={APP_ID}\n\
         MimeType={MIME_TYPE};\n\
         Terminal=false\n\
         Categories=AudioVideo;Audio;Midi;Sequencer;\n\
         StartupWMClass={APP_ID}\n",
        exec_argument(exe),
        escape_value(exe),
    );
    let mime = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="{MIME_TYPE}">
    <comment>Fast Forward song</comment>
    <glob pattern="*.ffp"/>
    <sub-class-of type="application/json"/>
    <generic-icon name="{APP_ID}"/>
    <icon name="{APP_ID}"/>
  </mime-type>
</mime-info>
"#
    );
    // Publish the entry only after its icon and MIME package are in place.
    write(&entry.icon, ICON)?;
    write(&entry.mime, &mime)?;
    write(&entry.desktop, &desktop)?;
    let missing = entry.refresh_caches()?;
    output::launcher_installed(
        &entry.desktop,
        &entry.icon,
        &entry.mime,
        exe,
        &missing,
        json,
    )
}

fn exec_argument(exe: &str) -> String {
    if exe
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._+-".contains(&b))
    {
        return exe.to_owned();
    }
    let mut quoted = String::from("\"");
    for ch in exe.chars() {
        match ch {
            '"' | '`' | '$' | '\\' => quoted.push('\\'),
            '%' => quoted.push('%'),
            _ => {}
        }
        quoted.push(ch);
    }
    quoted.push('"');
    // The desktop entry reader unescapes the string before parsing Exec quotes.
    escape_value(&quoted)
}

fn escape_value(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\t', "\\t")
}

fn write(path: &Path, contents: &str) -> Result<()> {
    let parent = path
        .parent()
        .expect("launcher paths have a parent directory");
    fs::create_dir_all(parent).with_context(|| format!("could not create {}", parent.display()))?;
    write_atomic(path, true, |file| file.write_all(contents.as_bytes()))
        .with_context(|| format!("could not write {}", path.display()))
}

pub(crate) fn remove(json: bool) -> Result<()> {
    let entry = Entry::for_user()?;
    let mut removed = false;
    for path in [&entry.desktop, &entry.mime, &entry.icon] {
        match fs::remove_file(path) {
            Ok(()) => removed = true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("could not remove {}", path.display()));
            }
        }
    }
    let missing = entry.refresh_caches()?;
    output::launcher_removed(removed, &missing, json)
}
