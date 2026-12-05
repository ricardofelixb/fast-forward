use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

use egui::FontDefinitions;
use notify::{
    Event, RecommendedWatcher, RecursiveMode, Watcher,
    event::{AccessKind, AccessMode},
};

use crate::{Palette, font};

/// The three desktop files that affect appearance.
#[derive(Clone, Debug)]
pub struct AppearancePaths {
    /// The Omarchy palette.
    pub colors: PathBuf,
    /// The Omarchy shell configuration.
    pub shell: PathBuf,
    /// The fontconfig configuration.
    pub fonts: PathBuf,
}

impl AppearancePaths {
    /// Locate the standard Omarchy and fontconfig files under a home directory.
    pub fn in_home(home: &Path) -> Self {
        Self {
            colors: home.join(".local/state/omarchy/current/theme/colors.toml"),
            shell: home.join(".config/omarchy/shell.toml"),
            fonts: home.join(".config/fontconfig/fonts.conf"),
        }
    }
}

/// One validated update to apply on the UI thread.
#[derive(Debug)]
pub enum AppearanceChange {
    /// A replacement palette.
    Palette(Palette),
    /// A replacement text size.
    Size(f32),
    /// A replacement set of font files.
    Fonts(FontDefinitions),
}

/// Owns the desktop file watcher. Dropping it stops updates.
#[derive(Debug)]
pub struct AppearanceWatch {
    signal: mpsc::Sender<Option<notify::Result<Event>>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl AppearanceWatch {
    /// Arm the watches and deliver changes on a background thread.
    ///
    /// # Errors
    /// Returns an error if the watcher or its worker cannot start.
    pub fn start(
        paths: AppearancePaths,
        changed: impl Fn(AppearanceChange) + Send + 'static,
    ) -> notify::Result<Self> {
        let (signal, events) = mpsc::channel();
        let callback = signal.clone();
        let mut watcher = notify::recommended_watcher(move |event| {
            callback.send(Some(event)).ok();
        })?;
        let mut watched = BTreeSet::new();
        rearm(&paths, &mut watcher, &mut watched);
        let mut palette = fs::read_to_string(&paths.colors)
            .ok()
            .map(|text| Palette::parse(&text))
            .unwrap_or_default();
        let mut size = font::text_size(&paths.shell);
        let mut font_config = fs::read(&paths.fonts).ok();
        let worker = thread::Builder::new()
            .name("ff-appearance".into())
            .spawn(move || {
                while let Ok(Some(event)) = events.recv() {
                    if let Ok(event) = &event
                        && event.kind.is_access()
                        && event.kind
                            != notify::EventKind::Access(AccessKind::Close(AccessMode::Write))
                    {
                        continue;
                    }
                    rearm(&paths, &mut watcher, &mut watched);
                    let affects = |file: &Path| {
                        event.as_ref().map_or(true, |event| {
                            event.need_rescan()
                                || event.paths.iter().any(|path| file.starts_with(path))
                        })
                    };
                    if affects(&paths.colors)
                        && let Ok(text) = fs::read_to_string(&paths.colors)
                        && let Some(next) = Palette::reload(&text)
                        && palette != next
                    {
                        palette = next.clone();
                        changed(AppearanceChange::Palette(next));
                    }
                    if affects(&paths.shell)
                        && let Some(next) = font::reload_size(&paths.shell)
                        && (size - next).abs() > f32::EPSILON
                    {
                        size = next;
                        changed(AppearanceChange::Size(next));
                    }
                    if affects(&paths.fonts) {
                        let next = fs::read(&paths.fonts).ok();
                        if next != font_config {
                            font_config = next;
                            changed(AppearanceChange::Fonts(font::matched_fonts()));
                        }
                    }
                }
            })
            .map_err(notify::Error::io)?;
        Ok(Self {
            signal,
            worker: Some(worker),
        })
    }
}

impl Drop for AppearanceWatch {
    fn drop(&mut self) {
        self.signal.send(None).ok();
        if let Some(worker) = self.worker.take() {
            worker.join().ok();
        }
    }
}

fn rearm(
    paths: &AppearancePaths,
    watcher: &mut RecommendedWatcher,
    watched: &mut BTreeSet<PathBuf>,
) {
    let mut next = BTreeSet::new();
    for file in [&paths.colors, &paths.shell, &paths.fonts] {
        // Keep the directory above each watched parent armed to see it replaced.
        let depth = if file == &paths.colors { 3 } else { 2 };
        for dir in file.ancestors().skip(1).take(depth) {
            if let Some(dir) = dir.ancestors().find(|path| path.is_dir()) {
                next.insert(dir.to_owned());
            }
        }
    }
    for dir in &next {
        watcher.watch(dir, RecursiveMode::NonRecursive).ok();
    }
    for dir in watched.difference(&next) {
        watcher.unwatch(dir).ok();
    }
    *watched = next;
}
