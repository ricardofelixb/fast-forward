use std::time::Duration;

use egui::{
    Align, ComboBox, Context, Frame, Id, IdSalt, Label, Layout, Modal, Popup, PopupCloseBehavior,
    RichText, ScrollArea, Stroke, TextWrapMode, Ui, UiBuilder, vec2,
};
use ff_core::{Command, Project};
use ff_engine::{
    RequestError, Status,
    audio::AudioStatus,
    input::{InputDevice, InputState, InputStatus},
};
use serde_json::Value;

use crate::{Palette, theme::show_focus};

mod hum;
mod track;

use track::TrackRoute;

#[derive(Debug, Default)]
pub(crate) struct Settings {
    devices: Option<Vec<InputDevice>>,
    device_error: Option<String>,
    buffer_error: Option<String>,
    track: TrackRoute,
    dropdown: Dropdown,
}

#[derive(Debug)]
enum DeviceAction {
    Refresh,
    Select(String),
    Off,
}

impl Settings {
    /// Draw Settings and return whether Escape dismissed it.
    pub(crate) fn show(
        &mut self,
        ctx: &Context,
        status: &Status,
        (project, generation): (&Project, u64),
        palette: &Palette,
        char_width: f32,
        mut execute: impl FnMut(Command) -> Result<Value, RequestError>,
    ) -> bool {
        let escape =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape && !self.dropdown.dismiss(ctx) {
            ctx.memory_mut(egui::Memory::stop_text_input);
            return true;
        }
        self.track.update(generation, project);
        if status.input.state == InputState::Active {
            // Input samples don't publish a session event. Terminal failures do.
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        let (buffer, action, channel_edit) = modal(ctx, palette, char_width, |ui| {
            ui.label(RichText::new("Settings").strong());
            ui.separator();
            let buffer = self.show_output_buffer(ui, status.audio.as_ref(), palette);
            ui.separator();
            let action = self.show_input(ui, &status.input, palette, &mut execute);
            ui.separator();
            ui.label(RichText::new("Track input").color(palette.accent()));
            let channel_edit = self
                .track
                .show(ui, project, &status.input, &mut self.dropdown);
            ui.separator();
            hum::show(ui, status, palette);
            ui.separator();
            show_diagnostics(ui, status, char_width);
            ui.label("Esc close");
            (buffer, action, channel_edit)
        });
        if escape {
            ctx.request_repaint();
        } else if let Some(frames) = buffer {
            self.buffer_error = execute(Command::AudioBuffer { frames })
                .err()
                .map(|error| error.message);
            ctx.request_repaint();
        } else if let Some(action) = action {
            self.device_error = match action {
                DeviceAction::Refresh => refresh_inputs(&mut self.devices, &mut execute).err(),
                DeviceAction::Select(device_id) => execute(Command::InputSelect { device_id })
                    .err()
                    .map(|error| error.message),
                DeviceAction::Off => execute(Command::InputOff).err().map(|error| error.message),
            };
            ctx.request_repaint();
        } else if let Some(command) = channel_edit {
            self.track.finish_edit(execute(command).map(|_| ()));
            ctx.request_repaint();
        }
        false
    }

    fn show_output_buffer(
        &mut self,
        ui: &mut Ui,
        output: Option<&AudioStatus>,
        palette: &Palette,
    ) -> Option<u32> {
        ui.label(RichText::new("Output buffer").color(palette.accent()));
        let Some(output) = output else {
            ui.add_enabled_ui(false, |ui| {
                self.dropdown
                    .show::<u32>(ui, "Output buffer", "No output stream", |_, _| None);
            });
            return None;
        };
        // The granted size can change without a session event, especially on PipeWire.
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        let sizes = [32, 64, 128, 256, 512, 1024];
        let current = output.buffer;
        let label = |frames| {
            let ms = f64::from(frames) * 1000.0 / f64::from(output.rate);
            format!("{frames} frames ({ms:.2} ms)")
        };
        let value = current.map_or_else(|| "Waiting for output".into(), label);
        let focus = current.filter(|n| sizes.contains(n)).unwrap_or(sizes[0]);
        let selected = self
            .dropdown
            .show(ui, "Output buffer", value, |ui, opening| {
                let mut selected = None;
                for frames in sizes {
                    if choice(
                        ui,
                        current == Some(frames),
                        label(frames),
                        opening && frames == focus,
                    ) {
                        selected = Some(frames);
                    }
                }
                selected
            });
        if let Some(error) = &self.buffer_error {
            ui.label(error);
        }
        selected
    }

    fn show_input(
        &mut self,
        ui: &mut Ui,
        input: &InputStatus,
        palette: &Palette,
        execute: &mut impl FnMut(Command) -> Result<Value, RequestError>,
    ) -> Option<DeviceAction> {
        ui.label(RichText::new("Microphone").color(palette.accent()));
        let value = input.selected.as_deref().map_or_else(
            || "No microphone".into(),
            |id| {
                self.devices
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .find(|device| device.id == id)
                    .map_or_else(|| id.to_owned(), device_label)
            },
        );
        let action = self
            .dropdown
            .show(ui, "Input device", value, |ui, opening| {
                if self.devices.is_none() {
                    self.device_error = refresh_inputs(&mut self.devices, execute).err();
                }
                let devices = self.devices.as_deref().unwrap_or_default();
                let mut action = choice(ui, input.selected.is_none(), "Off", opening)
                    .then_some(DeviceAction::Off);
                for device in devices {
                    if choice(
                        ui,
                        input.selected.as_ref() == Some(&device.id),
                        device_label(device),
                        false,
                    ) {
                        action = Some(DeviceAction::Select(device.id.clone()));
                    }
                }
                if matches!(input.state, InputState::Lost | InputState::Error)
                    && let Some(id) = &input.selected
                    && !devices.iter().any(|device| device.id == *id)
                    && choice(ui, false, format!("Retry {id}"), false)
                {
                    action = Some(DeviceAction::Select(id.clone()));
                }
                if devices.is_empty() && self.device_error.is_none() {
                    ui.label("No input devices found.");
                }
                if ui.button("Refresh inputs").clicked() {
                    action = Some(DeviceAction::Refresh);
                }
                action
            });
        let reason = input.reason.map(|reason| reason.to_string());
        if let Some(reason) = &reason {
            ui.label(reason);
        }
        if let Some(error) = &self.device_error
            && Some(error) != reason.as_ref()
        {
            ui.label(error);
        }
        action
    }
}

fn device_label(device: &InputDevice) -> String {
    format!("{} [{}]", device.name, device.id)
}

fn refresh_inputs(
    devices: &mut Option<Vec<InputDevice>>,
    execute: &mut impl FnMut(Command) -> Result<Value, RequestError>,
) -> Result<(), String> {
    let listed = devices.get_or_insert_with(Vec::new);
    let reply = execute(Command::InputList).map_err(|error| error.message)?;
    *listed =
        serde_json::from_value(reply).map_err(|error| format!("Invalid input list: {error}"))?;
    Ok(())
}

// Keep keyboard focus in the dropdown when it opens and return it on close.
#[derive(Debug, Default)]
pub(crate) struct Dropdown {
    trigger: Option<Id>,
}

impl Dropdown {
    pub(crate) fn is_open(&self, ctx: &Context) -> bool {
        self.trigger.is_some_and(|id| ComboBox::is_open(ctx, id))
    }

    pub(crate) fn dismiss(&mut self, ctx: &Context) -> bool {
        if let Some(id) = self.trigger.take()
            && ComboBox::is_open(ctx, id)
        {
            Popup::close_all(ctx);
            ctx.memory_mut(|memory| memory.request_focus(id));
            true
        } else {
            false
        }
    }

    pub(crate) fn trigger_id(ui: &Ui, label: &'static str) -> Id {
        // ComboBox hashes its salt before passing it to make_persistent_id.
        ui.make_persistent_id(IdSalt::new(label))
    }

    pub(crate) fn show<T>(
        &mut self,
        ui: &mut Ui,
        label: &'static str,
        value: impl Into<egui::WidgetText>,
        choices: impl FnOnce(&mut Ui, bool) -> Option<T>,
    ) -> Option<T> {
        let trigger = Self::trigger_id(ui, label);
        let opening = self.trigger != Some(trigger);
        let combo = ComboBox::from_id_salt(label).selected_text(value.into());
        let combo = if ui.layout().is_horizontal() {
            combo.width(0.0).wrap_mode(TextWrapMode::Extend)
        } else {
            combo.width(ui.available_width()).truncate()
        };
        let menu = combo
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                choices(ui, opening)
            });
        let response = menu.response.accessible_name(label);
        show_focus(ui, &response);
        if response.gained_focus() && !ui.clip_rect().contains_rect(response.rect) {
            response.scroll_to_me(None);
        }
        let trigger = response.id;
        if menu.inner.is_some() && ComboBox::is_open(ui.ctx(), trigger) {
            self.trigger = Some(trigger);
        } else if menu.inner.is_some() {
            self.trigger = None;
            response.request_focus();
        } else if self.trigger == Some(trigger) {
            self.trigger = None;
        }
        menu.inner.flatten()
    }
}

pub(crate) fn choice(
    ui: &mut Ui,
    selected: bool,
    label: impl Into<egui::WidgetText>,
    focus: bool,
) -> bool {
    let label = label.into();
    let salt = IdSalt::new(label.text());
    choice_with_id(ui, salt, selected, label, focus)
}

fn choice_with_id(
    ui: &mut Ui,
    salt: IdSalt,
    selected: bool,
    label: impl Into<egui::WidgetText>,
    focus: bool,
) -> bool {
    let id = ui.make_persistent_id(salt);
    let item = ui
        .scope_builder(UiBuilder::new().scope_id(id), |ui| {
            ui.selectable_label(selected, label)
        })
        .inner;
    if focus {
        item.request_focus();
    }
    show_focus(ui, &item);
    if item.clicked() {
        ui.close();
        return true;
    }
    false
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

fn show_diagnostics(ui: &mut Ui, status: &Status, char_width: f32) {
    if status.audio.is_none() {
        ui.label(
            status
                .audio_reason
                .as_ref()
                .map_or_else(|| "Silent".into(), |reason| format!("Silent: {reason}")),
        );
    }
    ui.collapsing("Details", |ui| {
        if let Some(config) = status.input.config {
            ui.label(if status.input.state == InputState::Active {
                "Microphone"
            } else {
                "Last opened microphone"
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{} Hz", config.sample_rate_hz));
                ui.label(format!("{} channels", config.channels));
            });
        }
        if let Some(output) = &status.audio {
            ui.label("Audio output");
            show_output(ui, output, char_width);
            // Callback errors do not publish a session change to wake the window.
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        } else if status.input.config.is_none() {
            ui.label("No active audio streams.");
        }
    });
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
        let project = Project::new("Test");
        let mut ui = Harness::builder().build_ui_state(
            move |ui, (settings, status, commands)| {
                settings.show(
                    ui.ctx(),
                    status,
                    (&project, 0),
                    &palette,
                    8.0,
                    capture_command(commands),
                );
            },
            reported_output(),
        );
        ui.run();
        ui.get_by_label("Details").click();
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
    fn hum_settings_reads_back_off_listening_and_lost() {
        use std::num::NonZeroU16;

        use egui::Key;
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
        let project = Project::new("Test");
        let mut ui = Harness::builder().build_ui_state(
            move |ui, (settings, status, commands, closed)| {
                if !*closed {
                    *closed = settings.show(
                        ui.ctx(),
                        status,
                        (&project, 0),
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
        ui.get_by_label("Armed track: t1, channel 2");
        assert!(ui.query_by_label("Enable Hum to MIDI").is_none());

        let status = &mut ui.state_mut().1;
        status.recording = true;
        status.hum.mode = HumMode::Active;
        status.hum.track = status.armed.clone();
        status.hum.channel = status.input.tracks[0].channel;
        status.hum.exclusive_midi = true;
        ui.run();
        ui.get_by_label("Hum to MIDI: Listening");
        ui.get_by_label("MIDI keyboard paused.");
        assert!(ui.query_by_label("Disable Hum to MIDI").is_none());

        let status = &mut ui.state_mut().1;
        status.input.state = InputState::Lost;
        status.input.tracks[0].state = TrackInputState::Unavailable;
        status.hum.mode = HumMode::Lost;
        status.hum.reason = Some(HumReason::Input(InputFailure::Disconnected));
        status.hum.exclusive_midi = false;
        ui.step();
        ui.get_by_label("Hum to MIDI: Lost");
        ui.get_by_label("The input device disconnected.");
        assert!(ui.query_by_label("Detected note: Silence").is_none());
        assert!(ui.query_by_label("Enable Hum to MIDI").is_none());
        ui.key_press(Key::Escape);
        ui.run();
        assert!(ui.state().3);
        assert!(ui.query_by_label("Settings").is_none());
        assert_eq!(ui.state().2, []);
    }

    #[test]
    fn hum_settings_reports_input_analysis_instead_of_the_held_note() {
        use ff_dsp::{HumAnalysis, HumSignal};
        use ff_engine::HumMode;

        let (_, mut status, _) = reported_output();
        status.hum.mode = HumMode::Active;
        let palette = Palette::default();
        let mut ui = Harness::builder().build_ui_state(
            move |ui, status| {
                hum::show(ui, status, &palette);
            },
            status,
        );
        ui.run();
        ui.get_by_label("Waiting for input");
        ui.state_mut().hum.held_pitch = Some(69);
        for (input_dbfs, signal, readout, diagnosis) in [
            (-65.0, HumSignal::TooQuiet, "-65.0", "Too quiet"),
            (-42.0, HumSignal::UnclearPitch, "-42.0", "Unclear pitch"),
            (-45.0, HumSignal::Detected(69), "-45.0", "Detected note: A4"),
        ] {
            ui.state_mut().hum.analysis = Some(HumAnalysis {
                input_dbfs,
                threshold_dbfs: -55.0,
                signal,
            });
            ui.run();
            ui.get_by_label(&format!("Input / threshold: {readout} / -55.0 dBFS"));
            ui.get_by_label(diagnosis);
        }
        ui.state_mut().hum.analysis = None;
        ui.state_mut().hum.mode = HumMode::Lost;
        ui.run();
        ui.get_by_label("Input / threshold: unavailable");
        assert!(ui.query_by_label("Detected note: A4").is_none());
    }

    #[test]
    fn scroll_reveals_the_callback_error_count_in_a_short_window() {
        let size = vec2(390.0, 280.0);
        let viewport = Rect::from_min_size(Pos2::ZERO, size);
        let palette = Palette::default();
        let project = Project::new("Test");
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
                    (&project, 0),
                    &palette,
                    char_width,
                    capture_command(commands),
                );
            },
            reported_output(),
        );
        ui.run();
        // At this size Details may start below the fold; reach it by keyboard.
        for _ in 0..3 {
            ui.key_press(egui::Key::Tab);
            ui.run();
        }
        ui.key_press(egui::Key::Enter);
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
