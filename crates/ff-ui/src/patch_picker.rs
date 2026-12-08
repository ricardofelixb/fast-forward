use std::{borrow::Cow, rc::Rc};

use egui::{
    Button, Context, Frame, Id, Key, Label, Modal, Modifiers, PointerButton, ScrollArea, Stroke,
    StrokeKind, TextEdit, TextStyle, TextWrapMode, Ui, WidgetText,
    scroll_area::{ScrollBarVisibility, ScrollSource},
    style::ScrollAnimation,
    vec2,
};
use ff_core::{
    CatalogEntry, CatalogFilter, CatalogId, CatalogKind, CatalogOrigin, Command, Note, Pitch,
    PreviewPolicy, Project, Track, TrackKind,
};
use ff_engine::sound_library::Library;

use crate::{
    Palette,
    keys::{self, PickerAction},
    patch_panel::kit::PadSlot,
    prompt::Prompt,
};

pub(crate) const ASSIGN: &str = "track patch";
pub(crate) const AUDITION: &str = "patch audition";
const WIDTH_CHARS: f32 = 48.0;
const PADDING: i8 = 4;
const BORDER: f32 = 1.0;
const HINT: &str = "/ or Ctrl+F search  Left/Right category\nUp/Down browse  Enter choose  Space hear\nDel delete  Esc clear/close  B close";
const SEARCH_HINT: &str = "Type to filter  Down/Enter results\nEsc clear/close";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    All,
    Named(&'static str),
    Project,
    Library,
}

impl Category {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Named(name) => name,
            Self::Project => "Project",
            Self::Library => "Library",
        }
    }

    fn entries<'a, 'query>(
        self,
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
                Self::All | Self::Named(_) => None,
            },
        }
        .apply(project.catalog().chain(library.entries()))
    }
}

fn categories(project: &Project, library: &Library) -> Vec<Category> {
    let mut categories = vec![Category::All];
    for name in Category::All
        .entries(project, library, "")
        .filter_map(|entry| entry.category)
    {
        let category = Category::Named(name);
        if !categories.contains(&category) {
            categories.push(category);
        }
    }
    categories.push(Category::Project);
    if library.entries().next().is_some() {
        categories.push(Category::Library);
    }
    categories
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
    track: String,
    mode: Mode,
    category: Category,
    query: String,
    search_focused: bool,
    row: usize,
    reveal: bool,
    selected: Option<(CatalogOrigin, String)>,
    library: Rc<Library>,
    removal: Option<(Command, u64, String)>,
}

pub(crate) enum Decision {
    Choose(Command),
    Audition(Command),
    Remove(Command, u64),
    Refused(String),
    Close,
    Unavailable(String),
}

impl PatchPicker {
    /// Reads the personal library once, so browsing never touches the disk.
    pub(crate) fn new(track: &Track, project: &Project, mode: Mode) -> Self {
        let selected = Self::assigned(&mode, track, project).map(|id| (id.origin, id.name.into()));
        Self {
            track: track.id().into(),
            mode,
            category: Category::All,
            query: String::new(),
            search_focused: false,
            row: 0,
            reveal: true,
            selected,
            library: Rc::new(Library::read()),
            removal: None,
        }
    }

    fn sync(&mut self, entries: &[CatalogEntry<'_>]) {
        let selected = self.selected();
        let row = entries
            .iter()
            .position(|entry| Some(entry.id) == selected)
            .unwrap_or_else(|| self.row.min(entries.len().saturating_sub(1)));
        self.select(entries, row);
    }

    fn select(&mut self, entries: &[CatalogEntry<'_>], row: usize) {
        let id = entries.get(row).map(|entry| entry.id);
        self.reveal |= row != self.row || id != self.selected();
        self.row = row;
        if id != self.selected() {
            self.selected = id.map(|id| (id.origin, id.name.into()));
        }
    }

    fn selected(&self) -> Option<CatalogId<'_>> {
        self.selected.as_ref().map(|(origin, name)| CatalogId {
            origin: *origin,
            name,
        })
    }

    fn assigned<'a>(mode: &Mode, track: &Track, project: &'a Project) -> Option<CatalogId<'a>> {
        if let Mode::Pad(slot) = mode {
            let pad = slot.pad(project).ok()??;
            let (_, id) = project.resolve_pad(CatalogOrigin::Project, pad).ok()?;
            return Some(id);
        }
        project
            .resolve_sound(track.patch())
            .ok()
            .map(|entry| entry.id)
    }

    fn entries<'a>(&self, project: &'a Project, library: &'a Library) -> Vec<CatalogEntry<'a>> {
        if self.mode.browses() {
            return self
                .category
                .entries(project, library, &self.query)
                .collect();
        }
        let kind = if matches!(self.mode, Mode::Kit) {
            CatalogKind::Kit
        } else {
            CatalogKind::Patch
        };
        project
            .catalog()
            .chain(library.entries())
            .filter(|entry| entry.kind() == kind)
            .collect()
    }

    fn track<'a>(&self, project: &'a Project) -> Result<&'a Track, String> {
        let track = project
            .track(&self.track)
            .ok()
            .filter(|track| track.kind() == TrackKind::Notes)
            .ok_or_else(|| format!("Track {} is gone.", self.track))?;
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
        self.library = Rc::new(Library::read());
        if self.category == Category::Library && self.library.entries().next().is_none() {
            self.category = Category::All;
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
        let library = Rc::clone(&self.library);
        let mut entries = self.entries(project, &library);
        self.sync(&entries);
        while let Some(key) = keys::picker_pressed(ctx) {
            let decision = match key {
                PickerAction::Category(delta) if self.mode.browses() => {
                    let categories = categories(project, &library);
                    let index = categories
                        .iter()
                        .position(|&category| category == self.category)
                        .unwrap_or(0);
                    let category = categories[index
                        .saturating_add_signed(isize::from(delta))
                        .min(categories.len() - 1)];
                    self.change_category(category, (project, &library), track, &mut entries)
                }
                PickerAction::Choose => self.choice(track, project),
                PickerAction::Hear => self.audition(track, project, &entries),
                PickerAction::Delete => {
                    let entry = entries.get(self.row)?;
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
                    entries = self.entries(project, &library);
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
        (project, library): (&'a Project, &'a Library),
        track: &Track,
        entries: &mut Vec<CatalogEntry<'a>>,
    ) -> Option<Decision> {
        if category == self.category {
            return None;
        }
        let previous = entries.get(self.row).map(|entry| entry.id);
        self.category = category;
        *entries = category.entries(project, library, &self.query).collect();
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
        entries: &[CatalogEntry<'_>],
    ) -> Option<Decision> {
        let entry = entries.get(self.row)?;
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
            track: Some(self.track.clone()),
        }))
    }

    fn choice(&self, track: &Track, project: &Project) -> Option<Decision> {
        let item = self.selected()?;
        if Self::assigned(&self.mode, track, project) == Some(item) {
            return Some(Decision::Close);
        }
        let patch = item.reference().into_owned();
        Some(Decision::Choose(match &self.mode {
            Mode::Pad(slot) => slot.set(patch, None, None),
            Mode::Browse | Mode::Kit => Command::TrackPatch {
                track: self.track.clone(),
                patch,
            },
        }))
    }

    fn clear_query(&mut self) {
        self.query.clear();
        self.row = 0;
    }

    fn draw_search(&mut self, ui: &mut Ui, clipboard: &Prompt) -> bool {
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
                .hint_text("Search sounds")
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

    fn draw_categories(&self, ui: &mut Ui, project: &Project, library: &Library) -> Category {
        ui.horizontal_wrapped(|ui| {
            let mut category = self.category;
            for item in categories(project, library) {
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
        let library = Rc::clone(&self.library);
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
                draw_warnings(ui, library.warnings());
                let simple = !self.mode.browses();
                let category = if simple {
                    self.category
                } else {
                    self.draw_categories(ui, project, &library)
                };
                if !simple && self.draw_search(ui, clipboard) {
                    return Some(Decision::Close);
                }
                let mut entries = self.entries(project, &library);
                self.sync(&entries);
                let preview =
                    self.change_category(category, (project, &library), track, &mut entries);
                let hint = WidgetText::from(if self.search_focused {
                    SEARCH_HINT
                } else if simple {
                    "Up/Down select  Enter choose  Space hear\nDel delete  Esc close"
                } else {
                    HINT
                })
                .into_galley(
                    ui,
                    Some(TextWrapMode::Wrap),
                    inner_width,
                    TextStyle::Body,
                );
                let chrome = ui.cursor().top() - top
                    + frame_space
                    + hint.size().y
                    + ui.spacing().item_spacing.y;
                let clicked = if entries.is_empty() {
                    ui.label(if self.query.is_empty() {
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
    entries: &[CatalogEntry<'_>],
    (row, reveal): (usize, bool),
    assigned: Option<CatalogId<'_>>,
    char_width: f32,
    max_height: f32,
    simple: bool,
) -> Option<usize> {
    ui.spacing_mut().button_padding.x = 0.0;
    let row_height = ui.spacing().interact_size.y;
    let width = ui.available_width();
    let longest = entries
        .iter()
        .map(|entry| entry.id.name.len())
        .max()
        .unwrap_or(0);
    let category_width = entries
        .iter()
        .filter_map(|entry| entry.category)
        .map(str::len)
        .max()
        .unwrap_or(1);
    // Marks, origin, kind, category, and their separating spaces.
    let name_width = (0..=longest)
        .rev()
        .find(|len| (len + 22 + category_width) as f32 * char_width <= width)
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
                let item = entry.id;
                let name = item.name;
                let origin = item.origin.as_str();
                let selected = index == row;
                let cursor = if selected { '>' } else { ' ' };
                let current = if Some(item) == assigned { '*' } else { ' ' };
                let short_name = if name.len() > name_width {
                    let prefix = name.get(..name_width.saturating_sub(1)).unwrap_or("");
                    Cow::Owned(format!("{prefix}…"))
                } else {
                    Cow::Borrowed(name)
                };
                let category = entry.category.unwrap_or("—");
                let label = if simple {
                    format!("{cursor} {current} {short_name} ({origin})")
                } else {
                    let kind = match entry.kind() {
                        CatalogKind::Patch => "patch",
                        CatalogKind::Kit => "kit",
                    };
                    format!(
                        "{cursor} {current} {short_name:name_width$}  {origin}  {kind:5}  {category}"
                    )
                };
                let mut response = ui.add(
                    Button::selectable(selected, label)
                        .min_size(vec2(width, row_height))
                        .truncate(),
                );
                if name.len() > name_width {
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
