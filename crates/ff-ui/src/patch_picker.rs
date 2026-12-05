use egui::{
    Button, Context, Frame, Id, Label, Modal, PointerButton, ScrollArea, Stroke, TextStyle,
    scroll_area::{ScrollBarVisibility, ScrollSource},
    style::ScrollAnimation,
    vec2,
};
use ff_core::{Command, Patch, Project, Track, factory_patches};

use crate::{
    Palette,
    keys::{self, PickerAction},
};

pub(crate) const ASSIGN: &str = "track patch";
pub(crate) const AUDITION: &str = "patch audition";
const WIDTH_CHARS: f32 = 44.0;
const PADDING: i8 = 4;
const BORDER: f32 = 1.0;

#[derive(Debug)]
pub(crate) struct PatchPicker {
    track: String,
    row: usize,
    name: String,
}

pub(crate) enum Decision {
    Choose(Command),
    Audition {
        patch: String,
        pitch: u8,
        track: String,
    },
    Close,
    TrackGone(String),
}

impl PatchPicker {
    pub(crate) fn new(track: &Track, project: &Project) -> Self {
        let mut picker = Self {
            track: track.id().into(),
            row: 0,
            name: track.patch().into(),
        };
        picker.sync(project);
        picker
    }

    fn sync(&mut self, project: &Project) {
        let row = patches(project)
            .position(|(patch, _)| patch.name() == self.name)
            .unwrap_or_else(|| self.row.min(last_row(project)));
        self.select(project, row);
    }

    fn select(&mut self, project: &Project, row: usize) {
        self.row = row;
        let (patch, _) = patches(project).nth(row).expect("the cursor is in bounds");
        patch.name().clone_into(&mut self.name);
    }

    fn track<'a>(&self, project: &'a Project) -> Option<&'a Track> {
        project
            .tracks()
            .iter()
            .find(|track| track.id() == self.track)
            .map(AsRef::as_ref)
    }

    pub(crate) fn input(&mut self, ctx: &Context, project: &Project) -> Option<Decision> {
        let Some(track) = self.track(project) else {
            return Some(Decision::TrackGone(self.track.clone()));
        };
        self.sync(project);
        let last = last_row(project);
        while let Some(key) = keys::picker_pressed(ctx) {
            let row = match key {
                PickerAction::Move(delta) => {
                    self.row.saturating_add_signed(isize::from(delta)).min(last)
                }
                PickerAction::First => 0,
                PickerAction::Last => last,
                PickerAction::Choose => return Some(self.choice(track)),
                PickerAction::Hear => return Some(self.audition(track)),
                PickerAction::Close => return Some(Decision::Close),
            };
            if row != self.row {
                self.select(project, row);
                return Some(self.audition(track));
            }
        }
        None
    }

    fn audition(&self, track: &Track) -> Decision {
        Decision::Audition {
            patch: self.name.clone(),
            pitch: track
                .clips()
                .iter()
                .find_map(|clip| clip.notes().first())
                .map_or(60, |note| note.pitch().midi()),
            track: self.track.clone(),
        }
    }

    fn choice(&self, track: &Track) -> Decision {
        if self.name == track.patch() {
            Decision::Close
        } else {
            Decision::Choose(Command::TrackPatch {
                track: self.track.clone(),
                patch: self.name.clone(),
            })
        }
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
        self.sync(project);
        let frame = Frame::new()
            .fill(palette.background)
            .stroke(Stroke::new(BORDER, palette.muted))
            .inner_margin(PADDING);
        let id = Id::unique("instrument picker");
        let width = (WIDTH_CHARS * char_width).min(ctx.content_rect().width());
        let inner_width = (width - 2.0 * (f32::from(PADDING) + BORDER)).max(0.0);
        let mut clicked = None;
        Modal::new(id)
            .area(Modal::default_area(id).default_width(width).fade_in(false))
            .frame(frame)
            .backdrop_color(palette.background.gamma_multiply(0.0))
            .show(ctx, |ui| {
                ui.set_width(inner_width);
                ui.spacing_mut().button_padding.x = 0.0;
                ui.add(
                    Label::new(format!("Instrument  {} {}", track.id(), track.name())).truncate(),
                );
                let row_height = ui.spacing().interact_size.y;
                let chrome = 2.0
                    * (f32::from(PADDING)
                        + BORDER
                        + ui.text_style_height(&TextStyle::Body)
                        + ui.spacing().item_spacing.y);
                let max_height = (body_height - chrome).max(row_height);
                let longest = patches(project)
                    .map(|(patch, _)| patch.name().len())
                    .max()
                    .unwrap_or(0);
                // Four mark columns, two separating spaces, and a seven-letter kind.
                let name_width = (0..=longest)
                    .rev()
                    .find(|len| (len + 13) as f32 * char_width <= inner_width)
                    .unwrap_or(0);
                ScrollArea::vertical()
                    .max_height(max_height)
                    .min_scrolled_height(0.0)
                    .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
                    .scroll_source(ScrollSource::NONE)
                    .show(ui, |ui| {
                        for (index, (patch, kind)) in patches(project).enumerate() {
                            let name = patch.name();
                            let selected = index == self.row;
                            let cursor = if selected { '>' } else { ' ' };
                            let current = if name == track.patch() { '*' } else { ' ' };
                            let label = if name.len() > name_width
                                && let Some(prefix) =
                                    name_width.checked_sub(1).and_then(|len| name.get(..len))
                            {
                                format!("{cursor} {current} {prefix}…  {kind}")
                            } else {
                                format!("{cursor} {current} {name:name_width$}  {kind}")
                            };
                            let size = vec2(ui.available_width(), row_height);
                            let mut response = ui.add(
                                Button::selectable(selected, label)
                                    .min_size(size)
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
                    });
                ui.label("Enter choose  Space hear  Esc close");
            });
        self.select(project, clicked?);
        Some(self.choice(track))
    }
}

fn last_row(project: &Project) -> usize {
    // The factory kit is never empty.
    factory_patches().len() + project.patches().len() - 1
}

fn patches(project: &Project) -> impl Iterator<Item = (&Patch, &'static str)> {
    factory_patches()
        .iter()
        .map(|patch| (patch, "factory"))
        .chain(
            project
                .patches()
                .iter()
                .map(|patch| (patch.as_ref(), "project")),
        )
}
