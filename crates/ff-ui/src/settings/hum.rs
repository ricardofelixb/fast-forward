use egui::{Button, RichText, Ui};
use ff_core::Command;
use ff_dsp::PitchDetector;
use ff_engine::{
    HumMode, Status,
    input::{InputState, TrackInputState, TrackInputStatus},
};

use crate::{Palette, piano_roll::pitch_name};

pub(super) fn show(ui: &mut Ui, status: &Status, palette: &Palette) -> Option<Command> {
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
    let pitch = hum.held_pitch.filter(|_| listening);
    ui.label(format!(
        "Detected note: {}",
        pitch.map_or_else(|| "Silence".into(), pitch_name)
    ));
    ui.label("Live keyboard input pauses while listening.");

    if listening {
        return ui
            .button("Disable Hum to MIDI")
            .clicked()
            .then_some(Command::HumDisable);
    }
    let blocker = enable_blocker(status, route);
    let enable = ui.add_enabled(blocker.is_none(), Button::new("Enable Hum to MIDI"));
    if let Some(step) = blocker {
        ui.label(step);
    }
    enable.clicked().then_some(Command::HumEnable)
}

fn enable_blocker(status: &Status, route: Option<&TrackInputStatus>) -> Option<&'static str> {
    if status.audio.is_none() {
        Some("Start Fast Forward with working audio output.")
    } else if status.armed.is_none() {
        Some("Add and arm a note track.")
    } else if status.input.state != InputState::Active {
        Some("Use Choose input to select a working input device.")
    } else if !route.is_some_and(|route| route.state == TrackInputState::Active) {
        Some("Assign an available input channel to the armed track.")
    } else if !status
        .input
        .config
        .is_some_and(|config| PitchDetector::supports_rate(config.sample_rate_hz))
    {
        Some("Choose an input device with a sample rate from 32000 to 96000 Hz.")
    } else if status.recording {
        Some("Stop recording before enabling Hum to MIDI.")
    } else {
        None
    }
}
