use egui::{TextEdit, Ui};
use ff_core::Command;
use ff_engine::{
    RequestError,
    input::{TrackInputState, TrackInputStatus},
};

#[derive(Debug, Default)]
pub(super) struct TrackRoute {
    generation: Option<u64>,
    selected: Option<String>,
    picking: bool,
    draft: Option<String>,
    error: Option<String>,
}

impl TrackRoute {
    pub(super) fn update(&mut self, generation: u64, tracks: &[TrackInputStatus]) {
        if self.generation != Some(generation) {
            let selected = if self.generation.is_none() {
                tracks.first().map(|track| track.track.clone())
            } else {
                None
            };
            *self = Self {
                generation: Some(generation),
                selected,
                ..Self::default()
            };
        }
        if let Some(id) = &self.selected
            && !tracks.iter().any(|track| track.track == *id)
        {
            self.error = Some(format!("Track {id} no longer exists."));
            self.selected = None;
            self.draft = None;
        }
    }

    pub(super) fn cancel_picker(&mut self) -> bool {
        std::mem::take(&mut self.picking)
    }

    pub(super) fn picking(&self) -> bool {
        self.picking
    }

    pub(super) fn show(&mut self, ui: &mut Ui, tracks: &[TrackInputStatus]) -> Option<Command> {
        ui.push_id(("track route", self.generation), |ui| {
            self.show_route(ui, tracks)
        })
        .inner
    }

    fn show_route(&mut self, ui: &mut Ui, tracks: &[TrackInputStatus]) -> Option<Command> {
        if tracks.is_empty() {
            ui.label("No tracks to assign.");
        } else if ui.button("Choose track").clicked() {
            self.picking = !self.picking;
        }
        if self.picking {
            for track in tracks {
                let chosen = self.selected.as_deref() == Some(&track.track);
                let clicked = ui
                    .push_id(("choice", &track.track), |ui| {
                        ui.selectable_label(chosen, &track.track)
                    })
                    .inner
                    .clicked();
                if clicked {
                    self.selected = Some(track.track.clone());
                    self.picking = false;
                    self.draft = None;
                    self.error = None;
                }
            }
        }
        let command = if self.picking {
            None
        } else if let Some(track) = tracks
            .iter()
            .find(|track| self.selected.as_ref() == Some(&track.track))
        {
            ui.push_id(("assignment", &track.track), |ui| {
                self.show_channel(ui, track)
            })
            .inner
        } else {
            None
        };
        if let Some(error) = &self.error {
            ui.label(error);
        }
        command
    }

    fn show_channel(&mut self, ui: &mut Ui, track: &TrackInputStatus) -> Option<Command> {
        ui.label(format!("Track: {}", track.track));
        let reported = track
            .channel
            .map_or_else(|| "off".into(), |n| n.to_string());
        if let Some(channel) = track.channel {
            ui.label(format!("Channel {channel}: {}", track.state));
        } else {
            ui.label("Channel: off");
        }
        if let Some(peak) = track.peak_dbfs {
            ui.label(format!("Input peak: {peak:.1} dBFS"));
        } else if track.state == TrackInputState::Active {
            ui.label("Input peak: silent");
        } else {
            ui.label("Input peak: unavailable");
        }
        let mut channel = self.draft.clone().unwrap_or(reported);
        let apply = ui
            .horizontal_wrapped(|ui| {
                let label = ui.label("Input channel (or off)");
                if ui
                    .add(TextEdit::singleline(&mut channel).desired_width(56.0))
                    .labelled_by(label.id)
                    .changed()
                {
                    self.draft = Some(channel.clone());
                }
                ui.button("Apply channel").clicked()
            })
            .inner;
        if apply {
            match Command::parse_text("track input", &[&track.track, channel.trim()]) {
                Ok(command) => return Some(command),
                Err(error) => self.error = Some(error.message().to_owned()),
            }
        }
        None
    }

    pub(super) fn finish_edit(&mut self, result: Result<(), RequestError>) {
        match result {
            Ok(()) => {
                self.draft = None;
                self.error = None;
            }
            Err(error) => self.error = Some(error.message),
        }
    }
}
