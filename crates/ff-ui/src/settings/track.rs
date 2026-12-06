use egui::{TextEdit, Ui};
use ff_core::Command;
use ff_engine::{
    RequestError,
    input::{InputState, InputStatus, TrackInputState, TrackInputStatus},
};

use super::{Dropdown, choice};

#[derive(Debug, Default)]
pub(super) struct TrackRoute {
    generation: Option<u64>,
    selected: Option<String>,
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

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        input: &InputStatus,
        dropdown: &mut Dropdown,
    ) -> Option<Command> {
        ui.push_id(("track route", self.generation), |ui| {
            self.show_route(ui, input, dropdown)
        })
        .inner
    }

    fn show_route(
        &mut self,
        ui: &mut Ui,
        input: &InputStatus,
        dropdown: &mut Dropdown,
    ) -> Option<Command> {
        if input.tracks.is_empty() {
            ui.label("Add a track to assign an input channel.");
        } else {
            let value = self
                .selected
                .as_deref()
                .map_or_else(|| "Choose track".into(), |track| format!("Track: {track}"));
            let selected = dropdown.show(ui, "Track", value, |ui, opening| {
                let mut selected = None;
                for (index, track) in input.tracks.iter().enumerate() {
                    let chosen = self.selected.as_ref() == Some(&track.track);
                    if choice(ui, chosen, &track.track, opening && index == 0) {
                        selected = Some(track.track.clone());
                    }
                }
                selected
            });
            if let Some(selected) = selected {
                self.selected = Some(selected);
                self.draft = None;
                self.error = None;
            }
        }
        let command = input
            .tracks
            .iter()
            .find(|track| self.selected.as_ref() == Some(&track.track))
            .and_then(|track| {
                let channels = input
                    .config
                    .filter(|_| input.state == InputState::Active)
                    .map_or(0, |config| config.channels);
                ui.push_id(("channel", &track.track), |ui| {
                    self.show_channel(ui, track, channels, dropdown)
                })
                .inner
            });
        if let Some(error) = &self.error {
            ui.label(error);
        }
        command
    }

    fn show_channel(
        &mut self,
        ui: &mut Ui,
        track: &TrackInputStatus,
        channels: u16,
        dropdown: &mut Dropdown,
    ) -> Option<Command> {
        let value = match track.channel {
            Some(channel) if track.state == TrackInputState::Unavailable => {
                format!("Channel {channel}: unavailable")
            }
            Some(channel) => format!("Channel {channel}"),
            None => "Channel off".into(),
        };
        let selected = dropdown.show(ui, "Input channel", value, |ui, opening| {
            let mut selected =
                choice(ui, track.channel.is_none(), "Off", opening).then_some(ChannelChoice::Off);
            for channel in 1..=channels {
                if choice(
                    ui,
                    track.channel.is_some_and(|n| n.get() == channel),
                    format!("Channel {channel}"),
                    false,
                ) {
                    selected = Some(ChannelChoice::Number(channel));
                }
            }
            if choice(ui, self.draft.is_some(), "Other channel…", false) {
                selected = Some(ChannelChoice::Other);
            }
            selected
        });
        let open_editor = matches!(selected, Some(ChannelChoice::Other));
        match selected {
            Some(ChannelChoice::Off) => return self.command(track, "off"),
            Some(ChannelChoice::Number(channel)) => {
                return self.command(track, &channel.to_string());
            }
            Some(ChannelChoice::Other) => {
                self.draft.get_or_insert_with(|| {
                    track.channel.map_or_else(String::new, |n| n.to_string())
                });
                self.error = None;
            }
            None => {}
        }
        let command = if let Some(channel) = &mut self.draft {
            let apply = ui
                .horizontal_wrapped(|ui| {
                    let label = ui.label("Channel number");
                    let field = ui
                        .add(TextEdit::singleline(channel).desired_width(56.0))
                        .labelled_by(label.id);
                    if open_editor {
                        field.request_focus();
                    }
                    ui.button("Apply channel").clicked()
                })
                .inner;
            let channel = apply.then(|| channel.trim().to_owned());
            channel.and_then(|value| self.command(track, &value))
        } else {
            None
        };
        if let Some(peak) = track.peak_dbfs {
            ui.label(format!("Input peak: {peak:.1} dBFS"));
        } else if track.state == TrackInputState::Active {
            ui.label("Input peak: silent");
        } else if track.channel.is_some() {
            ui.label("Input peak: unavailable");
        }
        command
    }

    fn command(&mut self, track: &TrackInputStatus, channel: &str) -> Option<Command> {
        match Command::parse_text("track input", &[&track.track, channel]) {
            Ok(command) => Some(command),
            Err(error) => {
                self.error = Some(error.message().to_owned());
                None
            }
        }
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

enum ChannelChoice {
    Off,
    Number(u16),
    Other,
}
