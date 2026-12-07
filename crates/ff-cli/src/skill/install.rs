use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use ff_core::{CommandError, write_atomic};

use super::{reference, reference_names, text};
use crate::output;

pub(crate) enum ClaudeLink {
    Absent,
    Kept(PathBuf),
    Linked { path: PathBuf, changed: bool },
}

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
    changed |= update_reference_inventory(&references, &files)
        .with_context(|| format!("could not update references in {}", references.display()))?;
    let claude = link_claude(&home, &dir).context("could not link the skill into Claude Code")?;
    changed |= matches!(claude, ClaudeLink::Linked { changed: true, .. });
    output::skill_installed(&dir, &files, changed, &claude, json)
}

fn link_claude(home: &Path, shared: &Path) -> io::Result<ClaudeLink> {
    let claude = home.join(".claude");
    if !claude.is_dir() {
        return Ok(ClaudeLink::Absent);
    }

    let skills = claude.join("skills");
    fs::create_dir_all(&skills)?;
    let path = skills.join("fast-forward");
    let target = relative_target(&skills.canonicalize()?, &shared.canonicalize()?);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if !metadata.is_symlink() => return Ok(ClaudeLink::Kept(path)),
        Ok(_) => {
            if fs::read_link(&path)? == target {
                return Ok(ClaudeLink::Linked {
                    path,
                    changed: false,
                });
            }
            fs::remove_file(&path)?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    symlink(target, &path)?;
    Ok(ClaudeLink::Linked {
        path,
        changed: true,
    })
}

fn relative_target(from: &Path, to: &Path) -> PathBuf {
    // Both paths are canonical. Walk up to their common directory, then down to the skill.
    let common = from
        .components()
        .zip(to.components())
        .take_while(|(left, right)| left == right)
        .count();
    let mut target: PathBuf = from.components().skip(common).map(|_| "..").collect();
    target.extend(to.components().skip(common));
    if target.as_os_str().is_empty() {
        target.push(".");
    }
    target
}

fn update_reference_inventory(dir: &Path, files: &[String]) -> Result<bool> {
    // The inventory records what we installed, not everything in the directory.
    let inventory = dir.join(".ff-bundled");
    let current = files
        .iter()
        .filter_map(|file| file.strip_prefix("references/"))
        .collect::<Vec<_>>()
        .join("\n");
    let previous = match fs::symlink_metadata(&inventory) {
        Ok(metadata) if metadata.is_file() => fs::read_to_string(&inventory)?,
        Ok(_) => String::new(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error.into()),
    };
    let mut changed = false;
    for name in previous.lines() {
        let file = Path::new(name);
        if file.extension().is_none_or(|ext| ext != "md")
            || file.file_name().is_none_or(|base| base != name)
            || current.lines().any(|bundled| bundled == name)
        {
            continue;
        }
        let path = dir.join(file);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                fs::remove_file(path)?;
                changed = true;
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(changed | write_if_changed(&inventory, &current)?)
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
