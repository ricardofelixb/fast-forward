use std::sync::Arc;

use egui::{Align, Button, Label, Layout, Rect, Ui, UiBuilder};
use ff_core::{Project, Track};

use crate::{mixer_view::pan_label, timeline};

pub(crate) fn draw<'a>(
    ui: &mut Ui,
    pane: Rect,
    row_height: f32,
    tracks: &'a [Arc<Track>],
    project: &Project,
    armed: Option<&str>,
    header: &str,
) -> Option<&'a str> {
    ui.put(
        timeline::row(pane, row_height, 0),
        Label::new(header).truncate(),
    );
    let mut clicked = None;
    for (index, track) in tracks.iter().enumerate() {
        let selected = armed == Some(track.id());
        let mark = if selected { ">" } else { " " };
        let mute = if track.muted() { " M" } else { "" };
        let solo = if track.soloed() { " S" } else { "" };
        let pan = pan_label(track.pan());
        let text = format!(
            "{mark} {} {}  [{}]  {:+.1} dB {pan}{mute}{solo}",
            track.id(),
            track.name(),
            track.patch(),
            track.volume_db()
        );
        let row = timeline::row(pane, row_height, index + 1);
        if ui
            .scope_builder(
                UiBuilder::new()
                    .max_rect(row)
                    .layout(Layout::left_to_right(Align::Center).with_main_align(Align::Min)),
                |ui| {
                    if !project.audible(track) {
                        ui.multiply_opacity(0.5);
                    }
                    ui.add(
                        Button::selectable(selected, text)
                            .min_size(row.size())
                            .truncate(),
                    )
                },
            )
            .inner
            .clicked()
        {
            clicked = Some(track.id());
        }
    }
    clicked
}
