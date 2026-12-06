use egui::{RichText, Ui};
use ff_dsp::HumSignal;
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
    if let Some(analysis) = &hum.analysis {
        ui.label(format!(
            "Input / threshold: {:.1} / {:.1} dBFS",
            analysis.input_dbfs, analysis.threshold_dbfs
        ));
        match analysis.signal {
            HumSignal::Detected(pitch) => ui.label(format!("Detected note: {}", pitch_name(pitch))),
            signal => ui.label(signal.to_string()),
        };
    } else {
        ui.label("Input / threshold: unavailable");
        if listening {
            ui.label("Waiting for input");
        }
    }
    if listening {
        ui.label("MIDI keyboard paused.");
    }
}
