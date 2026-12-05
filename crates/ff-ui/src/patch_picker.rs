use egui::{Button, Context, Frame, Id, Label, Modal, PointerButton, Stroke, vec2};
use ff_core::{Command, Patch, Project, Track, factory_patches};

use crate::{
    Palette,
    keys::{self, PickerAction},
};

pub(crate) const COMMAND: &str = "track patch";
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
    Choose,
    Close,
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

    pub(crate) fn track_id(&self) -> &str {
        &self.track
    }

    pub(crate) fn track<'a>(&self, project: &'a Project) -> Option<&'a Track> {
        project
            .tracks()
            .iter()
            .find(|track| track.id() == self.track)
            .map(AsRef::as_ref)
    }

    pub(crate) fn input(&mut self, ctx: &Context, project: &Project) -> Option<Decision> {
        self.sync(project);
        let last = last_row(project);
        while let Some(key) = keys::picker_pressed(ctx) {
            let row = match key {
                PickerAction::Move(delta) => {
                    self.row.saturating_add_signed(isize::from(delta)).min(last)
                }
                PickerAction::First => 0,
                PickerAction::Last => last,
                PickerAction::Choose => return Some(Decision::Choose),
                PickerAction::Close => return Some(Decision::Close),
            };
            self.select(project, row);
        }
        None
    }

    pub(crate) fn choice(&self, project: &Project) -> Option<Command> {
        let track = self.track(project)?;
        (self.name != track.patch()).then(|| Command::TrackPatch {
            track: self.track.clone(),
            patch: self.name.clone(),
        })
    }

    pub(crate) fn draw(
        &mut self,
        ctx: &Context,
        project: &Project,
        palette: &Palette,
        char_width: f32,
    ) -> bool {
        let Some(track) = self.track(project) else {
            return false;
        };
        self.sync(project);
        let rows: Vec<_> = patches(project).collect();
        let frame = Frame::new()
            .fill(palette.background)
            .stroke(Stroke::new(BORDER, palette.muted))
            .inner_margin(PADDING);
        let id = Id::unique("instrument picker");
        let width = (WIDTH_CHARS * char_width).min(ctx.content_rect().width());
        let inner_width = (width - 2.0 * (f32::from(PADDING) + BORDER)).max(0.0);
        let mut clicked = false;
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
                let name_width = rows
                    .iter()
                    .map(|(patch, _)| patch.name().len())
                    .max()
                    .unwrap_or(0);
                for (index, (patch, kind)) in rows.into_iter().enumerate() {
                    let name = patch.name();
                    let selected = index == self.row;
                    let cursor = if selected { '>' } else { ' ' };
                    let current = if name == track.patch() { '*' } else { ' ' };
                    let label = format!("{cursor} {current} {name:name_width$}  {kind}");
                    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
                    let response = ui.add(
                        Button::selectable(selected, label)
                            .min_size(size)
                            .truncate(),
                    );
                    if response.clicked_by(PointerButton::Primary) {
                        self.select(project, index);
                        clicked = true;
                    }
                }
                ui.label("Enter choose  Esc close");
            });
        clicked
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
