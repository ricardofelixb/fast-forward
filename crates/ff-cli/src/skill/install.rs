use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use ff_core::{CommandError, write_atomic};

use super::{reference, reference_names, text};
use crate::output;

pub(crate) fn run(json: bool) -> Result<()> {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .ok_or_else(|| {
            CommandError::new(
                "invalid_home",
                "Skill installation needs an absolute HOME path. Set HOME to your home directory.",
                "Set HOME to the absolute path of your home directory.",
            )
        })?;
    let dir = home.join(".agents/skills/fast-forward");
    let references = dir.join("references");
    for destination in [&dir, &references] {
        if destination.is_symlink() {
            return Err(CommandError::new(
                "skill_linked",
                format!(
                    "{} is a link. Use the linked skill or remove the link before installing.",
                    destination.display()
                ),
                "Use the linked skill or remove the link before installing.",
            )
            .into());
        }
    }

    let mut bundled = vec![("SKILL.md".to_owned(), text())];
    for name in reference_names() {
        bundled.push((format!("references/{name}.md"), reference(name)?));
    }
    fs::create_dir_all(&references)
        .with_context(|| format!("could not create {}", references.display()))?;
    let mut changed = false;
    let mut files = Vec::new();
    for (name, contents) in bundled {
        changed |= write_if_changed(&dir.join(&name), &contents)?;
        files.push(name);
    }
    changed |= remove_stale_references(&references).with_context(|| {
        format!(
            "could not prune stale references in {}",
            references.display()
        )
    })?;
    output::skill_installed(&dir, &files, changed, json)
}

fn remove_stale_references(dir: &Path) -> io::Result<bool> {
    let mut changed = false;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "md")
            && !reference_names().any(|name| path.file_stem().is_some_and(|stem| stem == name))
            && entry.file_type()?.is_file()
        {
            fs::remove_file(path)?;
            changed = true;
        }
    }
    Ok(changed)
}

fn write_if_changed(path: &Path, text: &str) -> Result<bool> {
    if !path.is_symlink() {
        match fs::read(path) {
            Ok(current) if current == text.as_bytes() => return Ok(false),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("could not read {}", path.display()));
            }
        }
    }
    write_atomic(path, true, |file| file.write_all(text.as_bytes()))
        .with_context(|| format!("could not write {}", path.display()))?;
    Ok(true)
}
