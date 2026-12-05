use egui::{Button, Context, Frame, Id, Label, Modal, Stroke, vec2};
use ff_core::{Patch, Project, Track, factory_patches};

use crate::Palette;

const WIDTH_CHARS: f32 = 44.0;
const PADDING: i8 = 4;
const BORDER: f32 = 1.0;

#[derive(Debug)]
pub(crate) struct PatchPicker {
    track: String,
    name: String,
}

impl PatchPicker {
    pub(crate) fn new(track: &Track) -> Self {
        Self {
            track: track.id().into(),
            name: track.patch().into(),
        }
    }

    pub(crate) fn draw(
        &self,
        ctx: &Context,
        project: &Project,
        palette: &Palette,
        char_width: f32,
    ) {
        let Some(track) = project
            .tracks()
            .iter()
            .find(|track| track.id() == self.track)
        else {
            return;
        };
        let rows: Vec<_> = patches(project).collect();
        let frame = Frame::new()
            .fill(palette.background)
            .stroke(Stroke::new(BORDER, palette.muted))
            .inner_margin(PADDING);
        let id = Id::unique("instrument picker");
        let width = (WIDTH_CHARS * char_width).min(ctx.content_rect().width());
        let inner_width = (width - 2.0 * (f32::from(PADDING) + BORDER)).max(0.0);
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
                for (patch, kind) in rows {
                    let name = patch.name();
                    let selected = name == self.name;
                    let cursor = if selected { '>' } else { ' ' };
                    let current = if name == track.patch() { '*' } else { ' ' };
                    let label = format!("{cursor} {current} {name:name_width$}  {kind}");
                    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
                    ui.add(
                        Button::selectable(selected, label)
                            .min_size(size)
                            .truncate(),
                    );
                }
                ui.label("Enter choose  Esc close");
            });
    }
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
