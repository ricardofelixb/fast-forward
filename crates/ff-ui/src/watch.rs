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

/// The desktop files that affect appearance.
#[derive(Clone, Debug)]
pub struct AppearancePaths {
    /// The Omarchy palette.
    pub colors: PathBuf,
    /// The Omarchy shell configuration.
    pub shell: PathBuf,
    /// The fontconfig configuration.
    pub fonts: PathBuf,
    /// The presence of this Omarchy toggle disables animations.
    pub no_animations: PathBuf,
}

impl AppearancePaths {
    /// Locate the standard Omarchy and fontconfig files under a home directory.
    pub fn in_home(home: &Path) -> Self {
        Self {
            colors: home.join(".local/state/omarchy/current/theme/colors.toml"),
            shell: home.join(".config/omarchy/shell.toml"),
            fonts: home.join(".config/fontconfig/fonts.conf"),
            no_animations: home.join(".local/state/omarchy/toggles/hypr/no-animations.lua"),
        }
    }

    /// Read the effective motion preference, even without a watcher.
    #[must_use]
    pub fn motion_enabled(&self) -> bool {
        !self.no_animations.exists()
    }

    pub(crate) fn read(&self) -> (Palette, f32) {
        let palette = fs::read_to_string(&self.colors)
            .map_or_else(|_| Palette::default(), |text| Palette::parse(&text));
        (palette, font::text_size(&self.shell))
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
    /// Whether motion is enabled.
    Motion(bool),
}

/// Owns the desktop file watcher. Dropping it stops updates.
#[derive(Debug)]
pub struct AppearanceWatch {
    signal: mpsc::Sender<Option<notify::Result<Event>>>,
    worker: Option<thread::JoinHandle<()>>,
    initial_motion: bool,
}

impl AppearanceWatch {
    /// The starting preference from which the worker reports changes.
    pub(crate) fn initial_motion(&self) -> bool {
        self.initial_motion
    }

    /// Arm the watches, return the initial palette and size, and deliver later changes.
    ///
    /// # Errors
    /// Returns an error if the watcher or its worker cannot start.
    pub fn start(
        paths: AppearancePaths,
        changed: impl Fn(AppearanceChange) + Send + 'static,
    ) -> notify::Result<(Self, Palette, f32)> {
        let (signal, events) = mpsc::channel();
        let callback = signal.clone();
        let mut watcher = notify::recommended_watcher(move |event| {
            callback.send(Some(event)).ok();
        })?;
        let mut watched = BTreeSet::new();
        while rearm(&paths, &mut watcher, &mut watched) {}
        let (initial_palette, initial_size) = paths.read();
        let mut palette = initial_palette.clone();
        let mut size = initial_size;
        let mut font_config = fs::read(&paths.fonts).ok();
        let initial_motion = paths.motion_enabled();
        let mut motion = initial_motion;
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
                    // More directories may have appeared before their ancestor was watched.
                    while rearm(&paths, &mut watcher, &mut watched) {}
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
                    if affects(&paths.no_animations) {
                        let next = paths.motion_enabled();
                        if next != motion {
                            motion = next;
                            changed(AppearanceChange::Motion(next));
                        }
                    }
                }
            })
            .map_err(notify::Error::io)?;
        Ok((
            Self {
                signal,
                worker: Some(worker),
                initial_motion,
            },
            initial_palette,
            initial_size,
        ))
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
) -> bool {
    let mut next = BTreeSet::new();
    for file in [
        &paths.colors,
        &paths.shell,
        &paths.fonts,
        &paths.no_animations,
    ] {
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
    let changed = *watched != next;
    *watched = next;
    changed
}
