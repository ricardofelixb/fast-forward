use egui::{Button, Frame as Surface, Grid, Label, Margin, RichText, Role, Sense, Ui, WidgetInfo};
use ff_core::{
    AudioClip, AudioSwing, CLIP_PITCH_CENTS, Clip, Command, SwingGrid, Track, shift_label,
    split_shift,
};

use super::{Edit, Frame, graphs, heading};
use crate::{
    Palette,
    timeline::audio::{Waveform, curve_name, step_gain, step_offset},
};

pub(super) fn draw(
    ui: &mut Ui,
    tempo: f64,
    track: &Track,
    palette: &Palette,
    frame: &Frame<'_>,
) -> Option<Edit> {
    Surface::new()
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            let Some((clip, audio)) = frame
                .audio_clip
                .and_then(|clip| Some((clip, clip.audio()?)))
            else {
                heading(ui, "Audio clip");
                ui.label(RichText::new("No audio clip selected").color(palette.muted));
                return None;
            };
            ui.push_id(clip.id(), |ui| {
                heading(ui, format!("Audio clip {}", clip.id()));
                ui.add(Label::new(RichText::new(audio.file()).color(palette.muted)).truncate())
                    .on_hover_text(audio.file());
                ui.add_space(4.0);
                draw_waveform(
                    ui,
                    audio,
                    clip.first_pass_length().beats() * audio.source_seconds_per_beat(tempo),
                    track,
                    palette,
                    frame,
                );
                ui.separator();
                controls(ui, clip, audio, frame.generation)
            })
            .inner
        })
        .inner
}

fn draw_waveform(
    ui: &mut Ui,
    audio: &AudioClip,
    source_seconds: f64,
    track: &Track,
    palette: &Palette,
    frame: &Frame<'_>,
) {
    let waveform = Waveform::load(audio, frame.status, frame.handle);
    match waveform {
        Waveform::Missing => {
            ui.label(RichText::new("Missing media").color(palette.red));
        }
        Waveform::Unavailable => {
            ui.label(RichText::new("Waveform unavailable").color(palette.muted));
        }
        Waveform::Cached(_) => {
            let rect = graphs::canvas(ui, 76.0, Sense::hover(), "Audio waveform", palette).rect;
            waveform.draw(
                audio.gain_db(),
                &ui.painter().with_clip_rect(rect),
                rect,
                palette.track_colour(track.id()),
                |x| audio.offset() + f64::from((x - rect.left()) / rect.width()) * source_seconds,
                |_| 1.0,
            );
        }
    }
}

fn controls(ui: &mut Ui, clip: &Clip, audio: &AudioClip, generation: u64) -> Option<Edit> {
    Grid::new("clip-controls")
        .num_columns(4)
        .min_col_width(0.0)
        .show(ui, |ui| {
            let gain = control(
                ui,
                "Gain",
                format!("{:+.2} dB", audio.gain_db()),
                [step_gain(clip, -1), step_gain(clip, 1)],
                Edit::Prompt {
                    prefix: format!("audio gain {}", clip.id()),
                    value: Some(audio.gain_db().to_string()),
                    generation: Some(generation),
                },
                generation,
            );
            let offset = control(
                ui,
                "Source start",
                format!("{:.3} s", audio.offset()),
                [step_offset(clip, -0.01), step_offset(clip, 0.01)],
                Edit::Prompt {
                    prefix: format!("audio offset {}", clip.id()),
                    value: Some(audio.offset().to_string()),
                    generation: Some(generation),
                },
                generation,
            );
            let cents = audio.pitch_cents();
            let (semitones, remainder) = split_shift(cents);
            let pitch = control(
                ui,
                "Pitch",
                shift_label(cents),
                [-100, 100].map(|step| step_pitch(clip.id(), cents, step)),
                Edit::Prompt {
                    prefix: format!("audio pitch {}", clip.id()),
                    value: Some(if remainder == 0 {
                        semitones.to_string()
                    } else {
                        format!("{semitones} --cents {remainder}")
                    }),
                    generation: Some(generation),
                },
                generation,
            );
            let swing = swing_control(ui, clip.id(), audio.swing(), generation);
            let source_tempo = audio
                .source_tempo()
                .map_or_else(|| "Native speed".to_owned(), |bpm| format!("{bpm} BPM"));
            for (label, value) in [
                ("Source tempo", source_tempo),
                ("Fade in", beat_length(audio.fade_in())),
                ("Fade out", beat_length(audio.fade_out())),
                ("Curve", curve_name(audio.curve()).to_owned()),
                ("Crossfade", beat_length(audio.crossfade())),
            ] {
                ui.label(label);
                ui.allocate_space(egui::Vec2::ZERO);
                ui.label(value);
                ui.end_row();
            }
            gain.or(offset).or(pitch).or(swing)
        })
        .inner
}

fn swing_control(
    ui: &mut Ui,
    clip: &str,
    swing: Option<AudioSwing>,
    generation: u64,
) -> Option<Edit> {
    let AudioSwing { grid, amount } = swing.unwrap_or(AudioSwing {
        grid: SwingGrid::Sixteenth,
        amount: 0.0,
    });
    let name = grid.name();
    let value = swing.map_or_else(|| "Off".to_owned(), |_| format!("{name} · {amount}%"));
    control(
        ui,
        "Swing",
        value,
        [-10.0, 10.0].map(|step| {
            let next = (amount + step).clamp(0.0, 100.0);
            (next.to_bits() != amount.to_bits()).then(|| Command::AudioSwing {
                clip: clip.to_owned(),
                grid,
                amount: next,
            })
        }),
        Edit::Prompt {
            prefix: format!("audio swing {clip}"),
            value: Some(format!("--grid {name} --amount {amount}")),
            generation: Some(generation),
        },
        generation,
    )
}

fn step_pitch(clip: &str, cents: i32, step: i32) -> Option<Command> {
    let next = (cents + step).clamp(*CLIP_PITCH_CENTS.start(), *CLIP_PITCH_CENTS.end());
    (next != cents).then(|| {
        let (semitones, cents) = split_shift(next);
        Command::AudioPitch {
            clip: clip.to_owned(),
            semitones,
            cents,
        }
    })
}

fn beat_length(beats: f64) -> String {
    let unit = if (beats - 1.0).abs() < f64::EPSILON {
        "beat"
    } else {
        "beats"
    };
    format!("{beats} {unit}")
}

fn control(
    ui: &mut Ui,
    label: &str,
    value: String,
    [decrease, increase]: [Option<Command>; 2],
    exact: Edit,
    generation: u64,
) -> Option<Edit> {
    ui.label(label);
    let label = label.to_ascii_lowercase();
    let down = nudge(ui, "−", &format!("Decrease {label}"), decrease);
    let prompt = ui
        .button(value)
        .on_hover_text("Enter an exact value")
        .clicked()
        .then_some(exact);
    let up = nudge(ui, "+", &format!("Increase {label}"), increase);
    ui.end_row();
    down.or(up)
        .map(|command| Edit::Parameters(command.into(), generation))
        .or(prompt)
}

fn nudge(ui: &mut Ui, text: &str, label: &str, command: Option<Command>) -> Option<Command> {
    let response = ui
        .add_enabled(command.is_some(), Button::new(text))
        .on_hover_text(label);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, response.enabled(), label));
    command.filter(|_| response.clicked())
}
