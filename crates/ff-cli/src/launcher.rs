use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use ff_core::write_atomic;
use ff_ui::APP_ID;

use crate::output;

const ICON: &str = include_str!("../assets/fast-forward.svg");

struct Entry {
    desktop: PathBuf,
    icon: PathBuf,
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
        })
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
         Terminal=false\n\
         Categories=AudioVideo;Audio;Midi;Sequencer;\n\
         StartupWMClass={APP_ID}\n",
        exec_argument(exe),
        escape_value(exe),
    );
    // Publish the entry only after its icon is in place.
    write(&entry.icon, ICON)?;
    write(&entry.desktop, &desktop)?;
    output::launcher_installed(&entry.desktop, &entry.icon, exe, json)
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
    for path in [&entry.desktop, &entry.icon] {
        match fs::remove_file(path) {
            Ok(()) => removed = true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("could not remove {}", path.display()));
            }
        }
    }
    output::launcher_removed(removed, json)
}
