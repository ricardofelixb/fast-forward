use std::borrow::Cow;

use egui::{
    Button, Context, Frame, Id, Label, Modal, PointerButton, ScrollArea, Stroke, TextStyle,
    TextWrapMode, Ui, WidgetText,
    scroll_area::{ScrollBarVisibility, ScrollSource},
    style::ScrollAnimation,
    vec2,
};
use ff_core::{
    CatalogEntry, CatalogFilter, CatalogId, CatalogKind, CatalogOrigin, Command, Note, Project,
    Track, TrackKind,
};

use crate::{
    Palette,
    keys::{self, PickerAction},
};

pub(crate) const ASSIGN: &str = "track patch";
pub(crate) const AUDITION: &str = "patch audition";
const WIDTH_CHARS: f32 = 48.0;
const PADDING: i8 = 4;
const BORDER: f32 = 1.0;
const HINT: &str = "Left/Right category  Up/Down browse\nEnter choose  Space hear  Esc/B close";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    All,
    Named(&'static str),
    Project,
}

impl Category {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Named(name) => name,
            Self::Project => "Project",
        }
    }

    fn entries(self, project: &Project) -> impl Iterator<Item = CatalogEntry<'_>> {
        project.filter_catalog(CatalogFilter {
            kind: Some(CatalogKind::Patch),
            category: if let Self::Named(name) = self {
                Some(name)
            } else {
                None
            },
            origin: (self == Self::Project).then_some(CatalogOrigin::Project),
            ..CatalogFilter::default()
        })
    }
}

fn categories(project: &Project) -> Vec<Category> {
    let mut categories = vec![Category::All];
    for name in Category::All
        .entries(project)
        .filter_map(|entry| entry.category)
    {
        let category = Category::Named(name);
        if !categories.contains(&category) {
            categories.push(category);
        }
    }
    categories.push(Category::Project);
    categories
}

#[derive(Debug)]
pub(crate) struct PatchPicker {
    track: String,
    category: Category,
    row: usize,
    selected: Option<(CatalogOrigin, String)>,
}

pub(crate) enum Decision {
    Choose(Command),
    Audition(Command),
    Close,
    TrackGone(String),
}

impl PatchPicker {
    pub(crate) fn new(track: &Track, project: &Project) -> Self {
        let selected = project
            .resolve_sound(track.patch())
            .ok()
            .map(|entry| (entry.id.origin, entry.id.name.into()));
        Self {
            track: track.id().into(),
            category: Category::All,
            row: 0,
            selected,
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
        self.row = row;
        let id = entries.get(row).map(|entry| entry.id);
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

    fn track<'a>(&self, project: &'a Project) -> Option<&'a Track> {
        project
            .track(&self.track)
            .ok()
            .filter(|track| track.kind() == TrackKind::Notes)
    }

    pub(crate) fn input(&mut self, ctx: &Context, project: &Project) -> Option<Decision> {
        let Some(track) = self.track(project) else {
            return Some(Decision::TrackGone(self.track.clone()));
        };
        let mut entries: Vec<_> = self.category.entries(project).collect();
        self.sync(&entries);
        while let Some(key) = keys::picker_pressed(ctx) {
            let decision = match key {
                PickerAction::Category(delta) => {
                    let categories = categories(project);
                    let index = categories
                        .iter()
                        .position(|&category| category == self.category)
                        .unwrap_or(0);
                    let category = categories[index
                        .saturating_add_signed(isize::from(delta))
                        .min(categories.len() - 1)];
                    self.change_category(category, project, track, &mut entries)
                }
                PickerAction::Choose => self.choice(track, project),
                PickerAction::Hear => self.audition(track),
                PickerAction::Close => Some(Decision::Close),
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
                        self.audition(track)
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
        track: &Track,
        entries: &mut Vec<CatalogEntry<'a>>,
    ) -> Option<Decision> {
        if category == self.category {
            return None;
        }
        let previous = entries.get(self.row).map(|entry| entry.id);
        self.category = category;
        *entries = category.entries(project).collect();
        self.sync(entries);
        if self.selected() == previous {
            None
        } else {
            self.audition(track)
        }
    }

    fn audition(&self, track: &Track) -> Option<Decision> {
        Some(Decision::Audition(Command::PatchAudition {
            patch: self.selected()?.reference().into_owned(),
            pitch: track
                .clips()
                .iter()
                .find_map(|clip| clip.notes().first())
                .map(Note::pitch),
            vel: None,
            length: None,
            track: Some(self.track.clone()),
        }))
    }

    fn choice(&self, track: &Track, project: &Project) -> Option<Decision> {
        let item = self.selected()?;
        Some(
            if project
                .resolve_sound(track.patch())
                .is_ok_and(|entry| entry.id == item)
            {
                Decision::Close
            } else {
                Decision::Choose(Command::TrackPatch {
                    track: self.track.clone(),
                    patch: item.reference().into_owned(),
                })
            },
        )
    }

    pub(crate) fn draw(
        &mut self,
        ctx: &Context,
        project: &Project,
        palette: &Palette,
        char_width: f32,
        body_height: f32,
    ) -> Option<Decision> {
        let Some(track) = self.track(project) else {
            return Some(Decision::TrackGone(self.track.clone()));
        };
        let mut entries: Vec<_> = self.category.entries(project).collect();
        self.sync(&entries);
        let assigned = project
            .resolve_sound(track.patch())
            .ok()
            .map(|entry| entry.id);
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
                // A larger category must not inherit the previous list's height limit.
                ui.set_max_height((body_height - frame_space).max(0.0));
                let top = ui.cursor().top();
                ui.add(
                    Label::new(format!("Instrument  {} {}", track.id(), track.name())).truncate(),
                );
                let category = ui
                    .horizontal_wrapped(|ui| {
                        let mut category = self.category;
                        for item in categories(project) {
                            if ui
                                .selectable_label(item == self.category, item.label())
                                .clicked_by(PointerButton::Primary)
                            {
                                category = item;
                            }
                        }
                        category
                    })
                    .inner;
                let preview = self.change_category(category, project, track, &mut entries);
                let hint = WidgetText::from(HINT).into_galley(
                    ui,
                    Some(TextWrapMode::Wrap),
                    inner_width,
                    TextStyle::Body,
                );
                let chrome = ui.cursor().top() - top
                    + frame_space
                    + hint.size().y
                    + ui.spacing().item_spacing.y;
                let clicked = draw_rows(
                    ui,
                    &entries,
                    self.row,
                    assigned,
                    char_width,
                    body_height - chrome,
                );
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

fn draw_rows(
    ui: &mut Ui,
    entries: &[CatalogEntry<'_>],
    row: usize,
    assigned: Option<CatalogId<'_>>,
    char_width: f32,
    max_height: f32,
) -> Option<usize> {
    if entries.is_empty() {
        ui.label("No patches in this category.");
        return None;
    }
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
        .scroll_source(ScrollSource::NONE)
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
                let label = format!(
                    "{cursor} {current} {short_name:name_width$}  {origin}  patch  {category}"
                );
                let mut response = ui.add(
                    Button::selectable(selected, label)
                        .min_size(vec2(width, row_height))
                        .truncate(),
                );
                if name.len() > name_width {
                    response = response.on_hover_text(name);
                }
                if selected {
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
