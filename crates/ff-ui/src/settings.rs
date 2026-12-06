use std::time::Duration;

use egui::{
    Align, Context, Frame, Id, Label, Layout, Modal, RichText, ScrollArea, Stroke, Ui, vec2,
};
use ff_core::Command;
use ff_engine::{
    RequestError, Status,
    audio::AudioStatus,
    input::{InputDevice, InputState, InputStatus},
};
use serde_json::Value;

use crate::Palette;

mod hum;
mod track;

use track::TrackRoute;

#[derive(Debug, Default)]
pub(crate) struct Settings {
    devices: Option<Vec<InputDevice>>,
    device_error: Option<String>,
    hum_error: Option<String>,
    track: TrackRoute,
}

#[derive(Debug)]
enum DeviceAction {
    Refresh,
    Close,
    Select(String),
    Off,
}

impl Settings {
    /// Draw Settings and return whether Escape dismissed it.
    pub(crate) fn show(
        &mut self,
        ctx: &Context,
        status: &Status,
        generation: u64,
        palette: &Palette,
        char_width: f32,
        mut execute: impl FnMut(Command) -> Result<Value, RequestError>,
    ) -> bool {
        let escape =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        self.track.update(generation, &status.input.tracks);
        if !escape && status.input.state == InputState::Active {
            // Input samples don't publish a session event. Terminal failures do.
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        let (action, channel_edit, hum_toggle) = modal(ctx, palette, char_width, |ui| {
            if escape {
                ui.disable();
            }
            ui.label(RichText::new("Settings").strong());
            ui.separator();
            let action = self.show_input(ui, &status.input, palette);
            let channel_edit = ui
                .add_enabled_ui(self.devices.is_none(), |ui| {
                    self.track.show(ui, &status.input.tracks)
                })
                .inner;
            ui.separator();
            let hum_toggle = hum::show(ui, status, palette);
            if let Some(error) = &self.hum_error {
                ui.label(error);
            }
            ui.separator();
            show_output_section(ui, status, palette, char_width);
            ui.add_space(6.0);
            let escape = if self.devices.is_some() {
                "Esc cancel input picker"
            } else if self.track.picking() {
                "Esc cancel track picker"
            } else {
                "Esc close"
            };
            ui.label(RichText::new(escape).color(palette.dark_foreground));
            (action, channel_edit, hum_toggle)
        });
        if escape {
            self.hum_error = None;
            ctx.memory_mut(egui::Memory::stop_text_input);
            ctx.request_repaint();
            if self.devices.is_some() {
                self.device_action(&mut execute, DeviceAction::Close);
            } else {
                return !self.track.cancel_picker();
            }
        } else if let Some(action) = action {
            self.track.cancel_picker();
            self.device_action(&mut execute, action);
            ctx.request_repaint();
        } else if let Some(command) = channel_edit {
            self.track.finish_edit(execute(command).map(|_| ()));
            ctx.request_repaint();
        } else if let Some(command) = hum_toggle {
            self.hum_error = execute(command).err().map(|error| error.message);
            ctx.request_repaint();
        }
        false
    }

    fn show_input(
        &self,
        ui: &mut Ui,
        input: &InputStatus,
        palette: &Palette,
    ) -> Option<DeviceAction> {
        ui.label(RichText::new("Audio input").color(palette.accent()));
        ui.label(format!("Input: {}", input.state));
        if let Some(reason) = input.reason {
            ui.label(reason.to_string());
        }
        if let Some(id) = &input.selected {
            ui.label(format!("Selected: {id}"));
        }
        if let Some(config) = input.config {
            ui.horizontal_wrapped(|ui| {
                if input.state != InputState::Active {
                    ui.label("Last opened:");
                }
                ui.label(format!("{} Hz", config.sample_rate_hz));
                ui.label(format!("{} channels", config.channels));
            });
        }
        let Some(devices) = &self.devices else {
            return ui
                .button("Choose input")
                .clicked()
                .then_some(DeviceAction::Refresh);
        };

        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Refresh inputs").clicked() {
                action = Some(DeviceAction::Refresh);
            }
            if ui.button("Off").clicked() {
                action = Some(DeviceAction::Off);
            }
            if ui.button("Cancel").clicked() {
                action = Some(DeviceAction::Close);
            }
        });
        if devices.is_empty() {
            ui.label("No input devices listed.");
        }
        for device in devices {
            let clicked = ui
                .push_id(&device.id, |ui| {
                    ui.button(format!("{} [{}]", device.name, device.id))
                })
                .inner
                .clicked();
            if clicked {
                action = Some(DeviceAction::Select(device.id.clone()));
            }
        }
        if matches!(input.state, InputState::Lost | InputState::Error)
            && let Some(id) = &input.selected
            && !devices.iter().any(|device| device.id == *id)
            && ui
                .push_id(("retry input", id), |ui| ui.button(format!("Retry {id}")))
                .inner
                .clicked()
        {
            action = Some(DeviceAction::Select(id.clone()));
        }
        if let Some(error) = &self.device_error
            && input
                .reason
                .is_none_or(|reason| reason.to_string() != *error)
        {
            ui.label(error);
        }
        action
    }

    fn device_action(
        &mut self,
        execute: &mut impl FnMut(Command) -> Result<Value, RequestError>,
        action: DeviceAction,
    ) {
        self.device_error = None;
        let reply = match action {
            DeviceAction::Close => {
                self.devices = None;
                return;
            }
            DeviceAction::Refresh => {
                self.devices.get_or_insert_with(Vec::new);
                match execute(Command::InputList) {
                    Ok(list) => match serde_json::from_value(list) {
                        Ok(list) => self.devices = Some(list),
                        Err(error) => {
                            self.device_error = Some(format!("Invalid input list: {error}"));
                        }
                    },
                    Err(error) => {
                        self.devices = Some(Vec::new());
                        self.device_error = Some(error.message);
                    }
                }
                return;
            }
            DeviceAction::Select(device_id) => execute(Command::InputSelect { device_id }),
            DeviceAction::Off => execute(Command::InputOff),
        };
        match reply {
            Ok(_) => self.devices = None,
            Err(error) => self.device_error = Some(error.message),
        }
    }
}

fn modal<R>(
    ctx: &Context,
    palette: &Palette,
    char_width: f32,
    contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let frame = Frame::new()
        .fill(palette.background)
        .stroke(Stroke::new(1.0, palette.muted))
        .inner_margin(12);
    let id = Id::unique("settings");
    let viewport = ctx.content_rect();
    let width = (44.0 * char_width).min(viewport.width());
    let margin = frame.total_margin().sum();
    Modal::new(id)
        .area(Modal::default_area(id).default_width(width).fade_in(false))
        .frame(frame)
        .backdrop_color(egui::Color32::TRANSPARENT)
        .show(ctx, |ui| {
            ui.set_width((width - margin.x).max(0.0));
            // Let the content grow beyond the area's previous size before scrolling.
            ui.set_max_height((viewport.height() - margin.y).max(0.0));
            ScrollArea::vertical()
                .min_scrolled_height(0.0)
                .show(ui, contents)
                .inner
        })
        .inner
}

fn show_output_section(ui: &mut Ui, status: &Status, palette: &Palette, char_width: f32) {
    ui.label(RichText::new("Audio output").color(palette.accent()));
    if let Some(output) = &status.audio {
        show_output(ui, output, char_width);
        // A callback error doesn't publish a session change to wake the window.
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    } else if let Some(reason) = &status.audio_reason {
        ui.label(format!("Silent: {reason}"));
    } else {
        ui.label("Silent");
    }
}

fn show_output(ui: &mut Ui, output: &AudioStatus, char_width: f32) {
    let rate = format!("{} Hz", output.rate);
    let buffer = output.buffer.map(|frames| format!("{frames} frames"));
    let errors = output.errors.to_string();
    let label_width = (17.0 * char_width).min(ui.available_width() * 0.45);
    for (label, value) in [
        ("Host", output.host.as_str()),
        ("Device", output.device.as_str()),
        ("Sample rate", &rate),
        ("Host buffer size", buffer.as_deref().unwrap_or("Unknown")),
        ("Callback errors", &errors),
    ] {
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2(label_width, 0.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_width(label_width);
                    ui.add(Label::new(label).wrap());
                },
            );
            ui.add(Label::new(value).wrap());
        });
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, FontId, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, Rect};
    use egui_kittest::{Harness, kittest::Queryable};
    use ff_engine::{Session, audio::AudioOptions};

    use super::*;

    fn reported_output() -> (Settings, Status, Vec<Command>) {
        let handle = Session::start_with_options(
            None,
            AudioOptions {
                no_audio: true,
                ..AudioOptions::default()
            },
            true,
        )
        .expect("start a device-free session");
        let mut status = handle.status();
        status.audio_reason = None;
        status.audio = Some(AudioStatus {
            host: "ALSA".into(),
            device: "Studio interface".into(),
            rate: 48_000,
            buffer: Some(256),
            errors: 3,
        });
        (Settings::default(), status, Vec::new())
    }

    fn capture_command(
        commands: &mut Vec<Command>,
    ) -> impl FnMut(Command) -> Result<Value, RequestError> + '_ {
        |command| {
            commands.push(command);
            Ok(Value::Null)
        }
    }

    #[test]
    fn device_details_use_the_reported_values_and_do_not_guess_buffer_size() {
        let palette = Palette::default();
        let mut ui = Harness::builder().build_ui_state(
            move |ui, (settings, status, commands)| {
                settings.show(
                    ui.ctx(),
                    status,
                    0,
                    &palette,
                    8.0,
                    capture_command(commands),
                );
            },
            reported_output(),
        );
        ui.run();
        for (label, value) in [
            ("Host", "ALSA"),
            ("Device", "Studio interface"),
            ("Sample rate", "48000 Hz"),
            ("Host buffer size", "256 frames"),
            ("Callback errors", "3"),
        ] {
            ui.get_by_label(label);
            ui.get_by_label(value);
        }

        let (_, status, _) = ui.state_mut();
        let output = status.audio.as_mut().unwrap();
        output.buffer = None;
        output.errors = 4;
        ui.run();
        ui.get_by_label("Unknown");
        ui.get_by_label("4");
        assert!(ui.query_by_label("256 frames").is_none());
        let commands = &ui.state().2;
        assert!(
            commands.is_empty(),
            "read-only Settings emitted {commands:?}"
        );
    }

    #[test]
    fn hum_settings_dispatches_only_user_toggles_and_follows_the_next_poll() {
        use std::num::NonZeroU16;

        use egui::Key;
        use egui_kittest::kittest::NodeT;
        use ff_engine::{
            HumMode, HumReason,
            input::{InputConfig, InputFailure, InputFormat, TrackInputState, TrackInputStatus},
        };

        let (settings, mut status, commands) = reported_output();
        status.armed = Some("t1".into());
        status.input.state = InputState::Active;
        status.input.config = Some(InputConfig {
            channels: 2,
            sample_rate_hz: 48_000,
            format: InputFormat::F32,
        });
        status.input.tracks.push(TrackInputStatus {
            track: "t1".into(),
            channel: NonZeroU16::new(2),
            state: TrackInputState::Active,
            peak_dbfs: None,
        });
        let palette = Palette::default();
        let mut ui = Harness::builder().build_ui_state(
            move |ui, (settings, status, commands, closed)| {
                if !*closed {
                    *closed = settings.show(
                        ui.ctx(),
                        status,
                        0,
                        &palette,
                        8.0,
                        capture_command(commands),
                    );
                }
            },
            (settings, status, commands, false),
        );
        ui.run();
        ui.get_by_label("Hum to MIDI: Off");
        assert!(matches!(&ui.state().2[..], []));
        for _ in 0..5 {
            ui.key_press(Key::Tab);
            ui.step();
        }
        assert!(ui.get_by_label("Enable Hum to MIDI").is_focused());
        assert!(matches!(&ui.state().2[..], []));
        ui.key_press(Key::Enter);
        ui.run();
        assert!(matches!(&ui.state().2[..], [Command::HumEnable]));
        ui.get_by_label("Hum to MIDI: Off");

        let status = &mut ui.state_mut().1;
        status.recording = true;
        status.hum.mode = HumMode::Active;
        status.hum.track = status.armed.clone();
        status.hum.channel = status.input.tracks[0].channel;
        status.hum.held_pitch = Some(69);
        status.hum.exclusive_midi = true;
        ui.step();
        ui.get_by_label("Hum to MIDI: Listening");
        ui.get_by_label("Detected note: A4");
        ui.get_by_label("Live keyboard input pauses while listening.");
        assert_eq!(ui.state().2.len(), 1);
        ui.get_by_label("Disable Hum to MIDI").click();
        ui.run();
        assert!(matches!(
            &ui.state().2[..],
            [Command::HumEnable, Command::HumDisable]
        ));
        ui.get_by_label("Hum to MIDI: Listening");

        let status = &mut ui.state_mut().1;
        status.input.state = InputState::Lost;
        status.input.tracks[0].state = TrackInputState::Unavailable;
        status.hum.mode = HumMode::Lost;
        status.hum.reason = Some(HumReason::Input(InputFailure::Disconnected));
        status.hum.held_pitch = None;
        status.hum.exclusive_midi = false;
        ui.step();
        ui.get_by_label("Hum to MIDI: Lost");
        ui.get_by_label("The input device disconnected.");
        ui.get_by_label("Use Choose input to select a working input device.");
        ui.get_by_label("Detected note: Silence");
        assert!(ui.query_by_label("Disable Hum to MIDI").is_none());
        let enable = ui.get_by_label("Enable Hum to MIDI");
        assert!(enable.accesskit_node().is_disabled());
        enable.click();
        ui.step();
        ui.key_press(Key::Escape);
        ui.run();
        assert!(ui.state().3);
        assert!(ui.query_by_label("Settings").is_none());
        assert_eq!(ui.state().2.len(), 2);
    }

    #[test]
    fn scroll_reveals_the_callback_error_count_in_a_short_window() {
        let size = vec2(390.0, 280.0);
        let viewport = Rect::from_min_size(Pos2::ZERO, size);
        let palette = Palette::default();
        let mut ui = Harness::builder().with_size(size).build_ui_state(
            move |ui, (settings, status, commands)| {
                let font = FontId::monospace(32.0);
                ui.ctx().all_styles_mut(|style| {
                    for id in style.text_styles.values_mut() {
                        *id = font.clone();
                    }
                    style.spacing.scroll.floating = false;
                });
                let char_width = ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M'));
                settings.show(
                    ui.ctx(),
                    status,
                    0,
                    &palette,
                    char_width,
                    capture_command(commands),
                );
            },
            reported_output(),
        );
        ui.run();
        assert!(
            ui.query_by_label("3")
                .is_none_or(|node| !viewport.contains_rect(node.rect())),
            "the test needs the error count to start below the viewport"
        );

        ui.event(Event::PointerMoved(viewport.center()));
        ui.step();
        ui.event(Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, -1400.0),
            modifiers: Modifiers::NONE,
            source: MouseWheelSource::Wheel,
            phase: egui::TouchPhase::Move,
        });
        ui.run();
        for label in ["Callback errors", "3"] {
            let bounds = ui.get_by_label(label).rect();
            assert!(
                viewport.contains_rect(bounds),
                "scrolling left {label} outside the viewport: {bounds:?}"
            );
        }
        let commands = &ui.state().2;
        assert!(
            commands.is_empty(),
            "read-only Settings emitted {commands:?}"
        );
    }
}
