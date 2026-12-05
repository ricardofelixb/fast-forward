use std::sync::Arc;

use egui::{Button, Label, Rect, Ui};
use ff_core::Track;

use crate::timeline;

pub(crate) fn draw<'a>(
    ui: &mut Ui,
    pane: Rect,
    row_height: f32,
    tracks: &'a [Arc<Track>],
    armed: Option<&str>,
) -> Option<&'a str> {
    ui.put(timeline::row(pane, row_height, 0), Label::new("tracks"));
    let mut clicked = None;
    for (index, track) in tracks.iter().enumerate() {
        let selected = armed == Some(track.id());
        let mark = if selected { ">" } else { " " };
        let mute = if track.muted() { "M" } else { " " };
        let text = format!(
            "{mark} {} {}  [{}]  {:+.1} dB {mute}",
            track.id(),
            track.name(),
            track.patch(),
            track.volume_db()
        );
        let row = timeline::row(pane, row_height, index + 1);
        if ui
            .put(
                row,
                Button::selectable(selected, text)
                    .min_size(row.size())
                    .truncate(),
            )
            .clicked()
        {
            clicked = Some(track.id());
        }
    }
    clicked
}
