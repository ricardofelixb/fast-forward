use egui::{RichText, Ui};
use ff_engine::{HumMode, Status};

use crate::{Palette, piano_roll::pitch_name};

pub(super) fn show(ui: &mut Ui, status: &Status, palette: &Palette) {
    let hum = &status.hum;
    let mode = match hum.mode {
        HumMode::Off => "Off",
        HumMode::Active => "Listening",
        HumMode::Lost => "Lost",
    };
    ui.label(RichText::new(format!("Hum to MIDI: {mode}")).color(palette.accent()));
    if let Some(reason) = hum.reason {
        ui.label(reason.to_string());
    }

    let route = status.armed.as_deref().and_then(|armed| {
        status
            .input
            .tracks
            .iter()
            .find(|track| track.track == armed)
    });
    let listening = hum.mode == HumMode::Active;
    let (track, channel) = if listening {
        (hum.track.as_deref(), hum.channel)
    } else {
        (
            status.armed.as_deref(),
            route.and_then(|route| route.channel),
        )
    };
    if let Some(track) = track {
        let channel = channel.map_or_else(|| "off".into(), |channel| channel.to_string());
        ui.label(format!("Armed track: {track}, channel {channel}"));
    } else {
        ui.label("Armed track: none");
    }
    if listening {
        let note = hum.held_pitch.map_or_else(|| "Silence".into(), pitch_name);
        ui.label(format!("Detected note: {note}"));
        ui.label("MIDI keyboard paused.");
    }
}
