use egui::{Button, ScrollArea, Ui, vec2};
use ff_core::Project;

pub(crate) fn draw(ui: &mut Ui, project: &Project, armed: Option<&str>) -> Option<String> {
    let mut clicked = None;
    ScrollArea::vertical().show(ui, |ui| {
        for track in project.tracks() {
            let selected = armed == Some(track.id());
            let mark = if selected { ">" } else { " " };
            let mute = if track.muted() { "M" } else { " " };
            let row = format!(
                "{mark} {} {}  [{}]  {:+.1} dB {mute}",
                track.id(),
                track.name(),
                track.patch(),
                track.volume_db()
            );
            let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
            if ui
                .add(Button::selectable(selected, row).min_size(size).truncate())
                .clicked()
            {
                clicked = Some(track.id().into());
            }
        }
    });
    clicked
}
