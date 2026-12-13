mod presets;

use std::{borrow::Cow, rc::Rc, time::Duration};

use egui::{
    Button, Context, Frame, Id, Key, Label, Modal, Modifiers, PointerButton, ScrollArea, Stroke,
    StrokeKind, TextEdit, TextStyle, TextWrapMode, Ui, WidgetText,
    scroll_area::{ScrollBarVisibility, ScrollSource},
    style::ScrollAnimation,
    vec2,
};
use ff_core::{
    CatalogEntry, CatalogFilter, CatalogId, CatalogKind, CatalogOrigin, Command, Note, Pitch,
    PreviewPolicy, Project, Track, TrackKey, TrackKind,
};
use ff_engine::{SessionHandle, sound_library::Library};
use presets::{Preset, Presets};

use crate::{
    Palette,
    keys::{self, PickerAction},
    patch_panel::kit::PadSlot,
    plugin_catalog::Plugin,
    prompt::Prompt,
};

pub(crate) const ASSIGN: &str = "track patch";
pub(crate) const ASSIGN_PLUGIN: &str = "track plugin";
pub(crate) const LOAD_PRESET: &str = "plugin preset load";
pub(crate) const AUDITION: &str = "patch audition";
const WIDTH_CHARS: f32 = 48.0;
const PADDING: i8 = 4;
const BORDER: f32 = 1.0;
const HINT: &str = "/ or Ctrl+F search  Left/Right category\nUp/Down browse  Enter choose  Space hear\nDel delete  Esc clear/close  B close";
const PLUGIN_HINT: &str = "/ or Ctrl+F search  Left/Right category\nUp/Down browse  Enter choose\nEsc clear/close  B close";
const SEARCH_HINT: &str = "Type to filter  Down/Enter results\nEsc clear/close";

#[derive(Clone, Debug, PartialEq, Eq)]
enum Category {
    All,
    Named(String),
    Project,
    Library,
    Plugins,
    Presets,
}

impl Category {
    fn label(&self) -> &str {
        match self {
            Self::All => "All",
            Self::Named(name) => name,
            Self::Project => "Project",
            Self::Library => "Library",
            Self::Plugins => "Plugins",
            Self::Presets => "Presets",
        }
    }

    fn entries<'a, 'query>(
        &'query self,
        project: &'a Project,
        library: &'a Library,
        query: &'query str,
    ) -> impl Iterator<Item = CatalogEntry<'a>> + use<'a, 'query> {
        CatalogFilter {
            search: Some(query),
            kind: None,
            category: if let Self::Named(name) = self {
                Some(name)
            } else {
                None
            },
            origin: match self {
                Self::Project => Some(CatalogOrigin::Project),
                Self::Library => Some(CatalogOrigin::Library),
                Self::All | Self::Named(_) | Self::Plugins | Self::Presets => None,
            },
        }
        .apply(project.catalog().chain(library.entries()))
    }
}

#[derive(Debug)]
struct Sounds {
    library: Library,
    plugins: Rc<[Plugin]>,
}

fn categories(project: &Project, sounds: &Sounds, presets: &Presets) -> Vec<Category> {
    let mut categories = vec![Category::All];
    for name in Category::All
        .entries(project, &sounds.library, "")
        .filter_map(|entry| entry.category)
    {
        let category = Category::Named(name.into());
        if !categories.contains(&category) {
            categories.push(category);
        }
    }
    categories.push(Category::Project);
    if sounds.library.entries().next().is_some() {
        categories.push(Category::Library);
    }
    if !sounds.plugins.is_empty() {
        categories.push(Category::Plugins);
    }
    if !matches!(presets, Presets::Hidden) {
        categories.push(Category::Presets);
    }
    categories
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowId<T> {
    Sound(CatalogOrigin, T),
    Plugin(T),
    Preset(T),
}

impl<T> RowId<T> {
    fn map<U>(self, f: impl FnOnce(T) -> U) -> RowId<U> {
        match self {
            Self::Sound(origin, name) => RowId::Sound(origin, f(name)),
            Self::Plugin(id) => RowId::Plugin(f(id)),
            Self::Preset(reference) => RowId::Preset(f(reference)),
        }
    }
}

#[derive(Clone, Copy)]
enum Entry<'a> {
    Sound(CatalogEntry<'a>),
    Plugin(&'a Plugin),
    Preset(&'a Preset),
}

impl<'a> Entry<'a> {
    fn id(self) -> RowId<&'a str> {
        match self {
            Self::Sound(entry) => RowId::Sound(entry.id.origin, entry.id.name),
            Self::Plugin(plugin) => RowId::Plugin(&plugin.id),
            Self::Preset(preset) => RowId::Preset(&preset.reference),
        }
    }

    fn name(self) -> &'a str {
        match self {
            Self::Sound(entry) => entry.id.name,
            Self::Plugin(plugin) => &plugin.name,
            Self::Preset(preset) => &preset.name,
        }
    }
}

#[derive(Debug)]
pub(crate) enum Mode {
    Browse,
    Kit,
    Pad(PadSlot),
}

impl Mode {
    fn browses(&self) -> bool {
        matches!(self, Self::Browse)
    }
}

#[derive(Debug)]
pub(crate) struct PatchPicker {
    track: TrackKey,
    opened_id: String,
    mode: Mode,
    category: Category,
    query: String,
    search_focused: bool,
    row: usize,
    reveal: bool,
    selected: Option<RowId<String>>,
    sounds: Rc<Sounds>,
    presets: presets::Catalog,
    removal: Option<(Command, u64, String)>,
}

pub(crate) enum Decision {
    Choose(Command),
    LoadPreset(Command),
    Audition(Command),
    Remove(Command, u64),
    Refused(String),
    Close,
    Unavailable(String),
}

impl PatchPicker {
    /// Reads the personal library once, so browsing never touches the disk.
    pub(crate) fn new(track: &Track, project: &Project, mode: Mode, plugins: Rc<[Plugin]>) -> Self {
        let selected = Self::assigned(&mode, track, project).map(|id| id.map(str::to_owned));
        Self {
            track: track.key(),
            opened_id: track.id().into(),
            mode,
            category: Category::All,
            query: String::new(),
            search_focused: false,
            row: 0,
            reveal: true,
            selected,
            sounds: Rc::new(Sounds {
                library: Library::read(),
                plugins,
            }),
            presets: presets::Catalog::default(),
            removal: None,
        }
    }

    fn sync(&mut self, entries: &[Entry<'_>]) {
        let selected = self.selected();
        let row = entries
            .iter()
            .position(|entry| Some(entry.id()) == selected)
            .unwrap_or_else(|| self.row.min(entries.len().saturating_sub(1)));
        self.select(entries, row);
    }

    fn select(&mut self, entries: &[Entry<'_>], row: usize) {
        let id = entries.get(row).map(|entry| entry.id());
        self.reveal |= row != self.row || id != self.selected();
        self.row = row;
        if id != self.selected() {
            self.selected = id.map(|id| id.map(str::to_owned));
        }
    }

    fn selected(&self) -> Option<RowId<&str>> {
        self.selected.as_ref().map(|id| match id {
            RowId::Sound(origin, name) => RowId::Sound(*origin, name.as_str()),
            RowId::Plugin(id) => RowId::Plugin(id.as_str()),
            RowId::Preset(reference) => RowId::Preset(reference.as_str()),
        })
    }

    fn assigned<'a>(mode: &Mode, track: &'a Track, project: &'a Project) -> Option<RowId<&'a str>> {
        let id = if let Mode::Pad(slot) = mode {
            let pad = slot.pad(project).ok()??;
            project.resolve_pad(CatalogOrigin::Project, pad).ok()?.1
        } else {
            if mode.browses()
                && let Some(id) = track.clap_id()
            {
                return Some(RowId::Plugin(id));
            }
            project.track_sound(track)?.id
        };
        Some(RowId::Sound(id.origin, id.name))
    }

    fn entries<'a>(
        &self,
        project: &'a Project,
        sounds: &'a Sounds,
        presets: &'a Presets,
    ) -> Vec<Entry<'a>> {
        if self.category == Category::Presets {
            let Presets::Ready(rows) = presets else {
                return Vec::new();
            };
            let query = self.query.to_lowercase();
            return rows
                .iter()
                .filter(|preset| preset.matches(&query))
                .map(Entry::Preset)
                .collect();
        }
        if self.mode.browses() {
            let mut entries = if self.category == Category::Plugins {
                Vec::new()
            } else {
                self.category
                    .entries(project, &sounds.library, &self.query)
                    .map(Entry::Sound)
                    .collect()
            };
            if matches!(self.category, Category::All | Category::Plugins) {
                let query = self.query.trim().to_lowercase();
                entries.extend(sounds.plugins.iter().filter_map(|plugin| {
                    let matches = query.is_empty() || {
                        let name = plugin.name.to_lowercase();
                        query.split_whitespace().all(|term| name.contains(term))
                    };
                    matches.then_some(Entry::Plugin(plugin))
                }));
            }
            return entries;
        }
        let kind = if matches!(self.mode, Mode::Kit) {
            CatalogKind::Kit
        } else {
            CatalogKind::Patch
        };
        project
            .catalog()
            .chain(sounds.library.entries())
            .filter(|entry| entry.kind() == kind)
            .map(Entry::Sound)
            .collect()
    }

    fn track<'a>(&self, project: &'a Project) -> Result<&'a Track, String> {
        let track = project
            .track_by_key(self.track)
            .filter(|track| track.kind() == TrackKind::Notes)
            .ok_or_else(|| format!("Track {} is gone.", self.opened_id))?;
        if let Mode::Pad(slot) = &self.mode {
            slot.pad(project)?;
        }
        Ok(track)
    }

    pub(crate) fn deletion_question(&self) -> Option<&str> {
        self.removal
            .as_ref()
            .map(|(_, _, question)| question.as_str())
    }

    pub(crate) fn refresh_library(&mut self) {
        self.sounds = Rc::new(Sounds {
            library: Library::read(),
            plugins: Rc::clone(&self.sounds.plugins),
        });
        if self.category == Category::Library && self.sounds.library.entries().next().is_none() {
            self.category = Category::All;
        }
    }

    pub(crate) fn poll_presets(
        &mut self,
        ctx: &Context,
        project: &Project,
        handle: &SessionHandle,
    ) {
        if self.category != Category::Presets || ctx.current_pass_index() != 0 {
            return;
        }
        if let Ok(track) = self.track(project) {
            self.presets.poll(track, handle);
            if matches!(self.presets.get(track), Presets::Hidden) {
                self.category = if self.sounds.plugins.is_empty() {
                    Category::All
                } else {
                    Category::Plugins
                };
            }
        }
    }

    pub(crate) fn input(
        &mut self,
        ctx: &Context,
        project: &Project,
        generation: u64,
    ) -> Option<Decision> {
        if self.removal.is_some() {
            let confirm = keys::patch_answer(ctx)?;
            let (command, generation, _) = self.removal.take()?;
            return confirm.then_some(Decision::Remove(command, generation));
        }
        let track = match self.track(project) {
            Ok(track) => track,
            Err(message) => return Some(Decision::Unavailable(message)),
        };
        // The search widget handles edits and focus exits before drawing the rows.
        if self.search_focused {
            return None;
        }
        let sounds = Rc::clone(&self.sounds);
        let presets = self.presets.get(track);
        let mut entries = self.entries(project, &sounds, &presets);
        self.sync(&entries);
        while let Some(key) = keys::picker_pressed(ctx) {
            let decision = match key {
                PickerAction::Category(delta) if self.mode.browses() => {
                    let categories = categories(project, &sounds, &presets);
                    let index = categories
                        .iter()
                        .position(|category| category == &self.category)
                        .unwrap_or(0);
                    let category = &categories[index
                        .saturating_add_signed(isize::from(delta))
                        .min(categories.len() - 1)];
                    self.change_category(
                        category.clone(),
                        project,
                        &sounds,
                        track,
                        &presets,
                        &mut entries,
                    )
                }
                PickerAction::Choose => self.choice(track, project),
                PickerAction::Hear => self.audition(track, project, &entries),
                PickerAction::Delete => {
                    let Entry::Sound(entry) = entries.get(self.row)? else {
                        continue;
                    };
                    let reference = entry.id.reference().into_owned();
                    if entry.id.origin == CatalogOrigin::Factory {
                        return Some(Decision::Refused(format!(
                            "Cannot delete factory sound {reference}."
                        )));
                    }
                    let question = format!("Delete {reference}? Y confirms, Esc cancels");
                    let command = match entry.kind() {
                        CatalogKind::Patch => Command::PatchRemove { name: reference },
                        CatalogKind::Kit => Command::KitRemove { kit: reference },
                    };
                    self.removal = Some((command, generation, question));
                    return None;
                }
                PickerAction::Search if self.mode.browses() => {
                    self.search_focused = true;
                    return None;
                }
                PickerAction::ClearOrClose if !self.query.is_empty() => {
                    self.clear_query();
                    entries = self.entries(project, &sounds, &presets);
                    self.sync(&entries);
                    None
                }
                PickerAction::ClearOrClose | PickerAction::Close => Some(Decision::Close),
                PickerAction::Category(_) | PickerAction::Search => None,
                PickerAction::Move(_) | PickerAction::First | PickerAction::Last => {
                    let last = entries.len().saturating_sub(1);
                    let row = match key {
                        PickerAction::Move(delta) => {
                            self.row.saturating_add_signed(isize::from(delta)).min(last)
                        }
                        PickerAction::First => 0,
                        _ => last,
                    };
                    if row == self.row {
                        None
                    } else {
                        self.select(&entries, row);
                        if self.mode.browses() {
                            self.audition(track, project, &entries)
                        } else {
                            None
                        }
                    }
                }
            };
            if decision.is_some() {
                return decision;
            }
        }
        None
    }

    fn change_category<'a>(
        &mut self,
        category: Category,
        project: &'a Project,
        sounds: &'a Sounds,
        track: &Track,
        presets: &'a Presets,
        entries: &mut Vec<Entry<'a>>,
    ) -> Option<Decision> {
        if category == self.category {
            return None;
        }
        let previous = entries.get(self.row).map(|entry| entry.id());
        self.category = category;
        *entries = self.entries(project, sounds, presets);
        self.sync(entries);
        if self.selected() == previous {
            None
        } else {
            self.audition(track, project, entries)
        }
    }

    fn audition(
        &self,
        track: &Track,
        project: &Project,
        entries: &[Entry<'_>],
    ) -> Option<Decision> {
        let Entry::Sound(entry) = entries.get(self.row)? else {
            return None;
        };
        let reference = entry.id.reference().into_owned();
        if entry.kind() == CatalogKind::Kit {
            return Some(Decision::Audition(Command::KitAudition {
                kit: reference,
                pad: None,
            }));
        }
        let pitch = match &self.mode {
            Mode::Pad(slot) => Some(
                slot.pad(project)
                    .ok()?
                    .map_or(Pitch::MIDDLE_C, |pad| pad.pitch),
            ),
            Mode::Browse if entry.preview == PreviewPolicy::Melodic => track
                .clips()
                .iter()
                .find_map(|clip| clip.notes().first())
                .map(Note::pitch),
            // Let the engine use the fixed hit's reference pitch and duration.
            Mode::Browse | Mode::Kit => None,
        };
        Some(Decision::Audition(Command::PatchAudition {
            patch: reference,
            pitch,
            vel: None,
            length: None,
            track: Some(track.id().into()),
        }))
    }

    fn choice(&self, track: &Track, project: &Project) -> Option<Decision> {
        let item = self.selected()?;
        if Self::assigned(&self.mode, track, project) == Some(item) {
            return Some(Decision::Close);
        }
        Some(Decision::Choose(match item {
            RowId::Plugin(id) => Command::TrackPlugin {
                track: track.id().into(),
                plugin: id.into(),
            },
            RowId::Preset(reference) => {
                return Some(Decision::LoadPreset(Command::PluginPresetLoad {
                    target: track.id().into(),
                    preset: reference.into(),
                    state: None,
                }));
            }
            RowId::Sound(origin, name) => {
                let patch = CatalogId { origin, name }.reference().into_owned();
                match &self.mode {
                    Mode::Pad(slot) => slot.set(patch, None, None),
                    Mode::Browse | Mode::Kit => Command::TrackPatch {
                        track: track.id().into(),
                        patch,
                    },
                }
            }
        }))
    }

    fn clear_query(&mut self) {
        self.query.clear();
        self.row = 0;
    }

    fn draw_search(&mut self, ui: &mut Ui, clipboard: &Prompt, category: &Category) -> bool {
        let id = ui.scope_id().with("search");
        let (escape, results) = if self.search_focused {
            ui.memory_mut(|memory| memory.request_focus(id));
            clipboard.paste_input(ui.ctx());
            ui.input_mut(|input| {
                let escape = input.consume_key(Modifiers::NONE, Key::Escape);
                let enter = input.consume_key(Modifiers::NONE, Key::Enter);
                let down = input.consume_key(Modifiers::NONE, Key::ArrowDown);
                (escape, enter || down)
            })
        } else {
            (false, false)
        };
        let edit = ui.add(
            TextEdit::singleline(&mut self.query)
                .id(id)
                .desired_width(ui.available_width())
                .hint_text(if *category == Category::Presets {
                    "Search presets"
                } else {
                    "Search sounds"
                })
                .return_key(None),
        );
        if edit.changed() {
            // Keep the selected ID if it survives, otherwise start at the top.
            self.row = 0;
        }
        // Losing OS window focus must not hand search keystrokes to the results.
        self.search_focused = ui.memory(|memory| memory.has_focus(id)) && !escape && !results;
        if self.search_focused {
            ui.painter().rect_stroke(
                edit.rect,
                0.0,
                ui.visuals().selection.stroke,
                StrokeKind::Inside,
            );
        } else if escape || results {
            edit.surrender_focus();
        }
        if escape {
            if self.query.is_empty() {
                return true;
            }
            self.clear_query();
        }
        false
    }

    fn draw_categories(&self, ui: &mut Ui, categories: Vec<Category>) -> Category {
        ui.horizontal_wrapped(|ui| {
            let mut category = self.category.clone();
            for item in categories {
                if ui
                    .selectable_label(item == self.category, item.label())
                    .clicked_by(PointerButton::Primary)
                {
                    category = item;
                }
            }
            category
        })
        .inner
    }

    fn hint(&self) -> &'static str {
        if self.search_focused {
            SEARCH_HINT
        } else if !self.mode.browses() {
            "Up/Down select  Enter choose  Space hear\nDel delete  Esc close"
        } else if matches!(self.category, Category::Plugins | Category::Presets)
            || matches!(self.selected(), Some(RowId::Plugin(_)))
        {
            PLUGIN_HINT
        } else {
            HINT
        }
    }

    pub(crate) fn draw(
        &mut self,
        ctx: &Context,
        project: &Project,
        palette: &Palette,
        char_width: f32,
        body_height: f32,
        clipboard: &Prompt,
    ) -> Option<Decision> {
        let track = match self.track(project) {
            Ok(track) => track,
            Err(message) => return Some(Decision::Unavailable(message)),
        };
        let assigned = Self::assigned(&self.mode, track, project);
        let sounds = Rc::clone(&self.sounds);
        let presets = self.presets.get(track);
        let frame = Frame::new()
            .fill(palette.background)
            .stroke(Stroke::new(BORDER, palette.muted))
            .inner_margin(PADDING);
        let id = Id::unique("instrument picker");
        let width = (WIDTH_CHARS * char_width).min(ctx.content_rect().width());
        let frame_space = 2.0 * (f32::from(PADDING) + BORDER);
        let inner_width = (width - frame_space).max(0.0);
        let previous_size = ctx.memory(|memory| memory.area_rect(id).map(|rect| rect.size()));
        let modal = Modal::new(id)
            .area(Modal::default_area(id).default_width(width).fade_in(false))
            .frame(frame)
            .backdrop_color(palette.background.gamma_multiply(0.0))
            .show(ctx, |ui| {
                ui.set_width(inner_width);
                if self.removal.is_some() {
                    ui.disable();
                }
                // A larger category must not inherit the previous list's height limit.
                ui.set_max_height((body_height - frame_space).max(0.0));
                let top = ui.cursor().top();
                let title = match &self.mode {
                    Mode::Browse => "Instrument".into(),
                    Mode::Kit => "Assign kit".into(),
                    Mode::Pad(slot) => format!("Target patch for MIDI {}", slot.note.midi()),
                };
                ui.add(Label::new(format!("{title}  {} {}", track.id(), track.name())).truncate());
                draw_warnings(ui, sounds.library.warnings());
                let simple = !self.mode.browses();
                let category = if simple {
                    self.category.clone()
                } else {
                    self.draw_categories(ui, categories(project, &sounds, &presets))
                };
                if !simple && self.draw_search(ui, clipboard, &category) {
                    return Some(Decision::Close);
                }
                let mut entries = self.entries(project, &sounds, &presets);
                self.sync(&entries);
                let preview =
                    self.change_category(category, project, &sounds, track, &presets, &mut entries);
                let hint = WidgetText::from(self.hint()).into_galley(
                    ui,
                    Some(TextWrapMode::Wrap),
                    inner_width,
                    TextStyle::Body,
                );
                let chrome = ui.cursor().top() - top
                    + frame_space
                    + hint.size().y
                    + ui.spacing().item_spacing.y;
                let clicked =
                    if self.category == Category::Presets && matches!(presets, Presets::Pending) {
                        ui.add_enabled(false, Button::new("Indexing presets…"));
                        ctx.request_repaint_after(Duration::from_millis(16));
                        None
                    } else if entries.is_empty() {
                        ui.label(if self.category == Category::Presets {
                            "No matching presets"
                        } else if self.query.is_empty() {
                            if matches!(self.mode, Mode::Kit) {
                                "No kits available. Create a kit first."
                            } else {
                                "No patches in this category."
                            }
                        } else {
                            "No matching sounds"
                        });
                        None
                    } else {
                        draw_rows(
                            ui,
                            &entries,
                            (self.row, !simple || std::mem::take(&mut self.reveal)),
                            assigned,
                            char_width,
                            body_height - chrome,
                            simple,
                        )
                    };
                ui.label(hint);
                if let Some(index) = clicked {
                    self.select(&entries, index);
                    self.choice(track, project)
                } else {
                    preview
                }
            });
        // The centered area positions its contents using the previous frame's size.
        if previous_size != Some(modal.response.rect.size()) {
            ctx.request_repaint();
        }
        modal.inner
    }
}

fn draw_warnings(ui: &mut Ui, warnings: &[String]) {
    if !warnings.is_empty() {
        ui.label(format!("Library warnings: {}", warnings.len()))
            .on_hover_ui(|ui| {
                for warning in warnings {
                    ui.label(warning);
                }
            });
    }
}

fn draw_rows(
    ui: &mut Ui,
    entries: &[Entry<'_>],
    (row, reveal): (usize, bool),
    assigned: Option<RowId<&str>>,
    char_width: f32,
    max_height: f32,
    simple: bool,
) -> Option<usize> {
    ui.spacing_mut().button_padding.x = 0.0;
    let row_height = ui.spacing().interact_size.y;
    let width = ui.available_width();
    let longest = entries
        .iter()
        .map(|entry| entry.name().chars().count())
        .max()
        .unwrap_or(0);
    // Leave room for the row marks and metadata. A long vendor must not hide the name.
    let metadata_width = entries
        .iter()
        .map(|entry| match entry {
            Entry::Sound(sound) => 22 + sound.category.map_or(1, str::len),
            Entry::Plugin(plugin) => 14 + plugin.vendor.chars().count().min(16),
            Entry::Preset(preset) => {
                8 + (preset.category.chars().count() + preset.collection.chars().count()).min(20)
                    + preset.marker().len()
            }
        })
        .max()
        .unwrap_or(0);
    let name_width = (0..=longest)
        .rev()
        .find(|len| (len + metadata_width) as f32 * char_width <= width)
        .unwrap_or(1);
    ScrollArea::vertical()
        .max_height(max_height.max(row_height))
        .min_scrolled_height(0.0)
        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
        .scroll_source(if simple {
            ScrollSource::MOUSE_WHEEL
        } else {
            ScrollSource::NONE
        })
        .show(ui, |ui| {
            let mut clicked = None;
            for (index, entry) in entries.iter().enumerate() {
                let name = entry.name();
                let selected = index == row;
                let cursor = if selected { '>' } else { ' ' };
                let current = if Some(entry.id()) == assigned { '*' } else { ' ' };
                let short_name = if name.chars().count() > name_width {
                    let prefix: String = name.chars().take(name_width.saturating_sub(1)).collect();
                    Cow::Owned(format!("{prefix}…"))
                } else {
                    Cow::Borrowed(name)
                };
                let label = match entry {
                    Entry::Plugin(plugin) => format!(
                        "{cursor} {current} {short_name:name_width$}  plugin  {}",
                        plugin.vendor
                    ),
                    Entry::Preset(preset) => format!(
                        "{cursor} {current} {short_name:name_width$}  {}",
                        preset.details()
                    ),
                    Entry::Sound(sound) => {
                        let origin = sound.id.origin.as_str();
                        if simple {
                            format!("{cursor} {current} {short_name} ({origin})")
                        } else {
                            let category = sound.category.unwrap_or("—");
                            let kind = match sound.kind() {
                                CatalogKind::Patch => "patch",
                                CatalogKind::Kit => "kit",
                            };
                            format!("{cursor} {current} {short_name:name_width$}  {origin}  {kind:5}  {category}")
                        }
                    }
                };
                let mut response = ui.add(
                    Button::selectable(selected, label)
                        .min_size(vec2(width, row_height))
                        .truncate(),
                );
                if let Entry::Plugin(plugin) = entry {
                    response = response.on_hover_ui(|ui| {
                        ui.label(&plugin.name);
                        if !plugin.vendor.is_empty() {
                            ui.label(&plugin.vendor);
                        }
                    });
                } else if let Entry::Preset(preset) = entry {
                    response = response.on_hover_ui(|ui| {
                        ui.label(&preset.name);
                        ui.label(&preset.category);
                        ui.label(&preset.collection);
                    });
                } else if matches!(short_name, Cow::Owned(_)) {
                    response = response.on_hover_text(name);
                }
                if selected && reveal {
                    response.scroll_to_me_animation(None, ScrollAnimation::none());
                }
                if response.clicked_by(PointerButton::Primary) {
                    clicked = Some(index);
                }
            }
            clicked
        })
        .inner
}
