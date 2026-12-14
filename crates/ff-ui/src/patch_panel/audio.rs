use egui::{
    Align2, Context, CursorIcon, Event, FontId, Frame as Surface, Grid, Key, Label, Margin,
    Modifiers, MouseWheelUnit, PointerButton, Rect, RichText, ScrollArea, Sense, Shape, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use ff_core::{
    AudioClip, CLIP_GAIN, CLIP_LOOPS, CLIP_PITCH_CENTS, Clip, Command, FadeCurve, SwingGrid, TEMPO,
    Ticks, Track, split_shift,
};

use super::{
    Edit, Frame, heading,
    pill::{PillOutcome, PillReset, PillScale, PillState},
};
use crate::{
    Palette, piano_roll,
    timeline::audio::{Waveform, curve_name},
};

const MAX_ZOOM: f64 = 64.0;
const RULER_HEIGHT: f32 = 16.0;

#[derive(Debug)]
pub(crate) struct AudioClipView {
    pills: PillState,
    clip_id: Option<String>,
    /// Normalized visible window `[view_start, view_end]` within `0.0..=1.0` of the clip's first pass.
    view_start: f64,
    view_end: f64,
    swing_grid: SwingGrid,
    last_wave_click: Option<(f64, egui::Pos2)>,
}

impl Default for AudioClipView {
    fn default() -> Self {
        Self {
            pills: PillState::default(),
            clip_id: None,
            view_start: 0.0,
            view_end: 1.0,
            swing_grid: SwingGrid::Sixteenth,
            last_wave_click: None,
        }
    }
}

impl AudioClipView {
    pub(crate) fn cancel_drag(&mut self) -> bool {
        self.pills.cancel_drag()
    }

    pub(crate) fn zoom_keys(&mut self, ctx: &Context) -> bool {
        let factor = ctx.input_mut(|input| {
            if input.consume_key(Modifiers::CTRL, Key::Equals)
                || input.consume_key(Modifiers::CTRL, Key::Plus)
            {
                Some(2.0)
            } else if input.consume_key(Modifiers::CTRL, Key::Minus) {
                Some(0.5)
            } else {
                None
            }
        });
        if let Some(factor) = factor {
            self.zoom_around(0.5, factor);
            true
        } else {
            false
        }
    }

    pub(crate) fn zoom_around(&mut self, anchor_frac: f64, factor: f64) {
        let anchor_frac = anchor_frac.clamp(0.0, 1.0);
        let old_span = (self.view_end - self.view_start).clamp(1.0 / MAX_ZOOM, 1.0);
        let anchor = self.view_start + anchor_frac * old_span;
        let new_span = (old_span / factor).clamp(1.0 / MAX_ZOOM, 1.0);
        let start = (anchor - anchor_frac * new_span).clamp(0.0, 1.0 - new_span);
        self.view_start = start;
        self.view_end = start + new_span;
    }

    pub(crate) fn pan_by(&mut self, delta_fraction: f64) {
        let span = (self.view_end - self.view_start).clamp(1.0 / MAX_ZOOM, 1.0);
        if span >= 1.0 {
            return;
        }
        let start = (self.view_start + delta_fraction * span).clamp(0.0, 1.0 - span);
        self.view_start = start;
        self.view_end = start + span;
    }

    pub(crate) fn reset_zoom(&mut self) {
        self.view_start = 0.0;
        self.view_end = 1.0;
    }

    fn sync_clip(&mut self, clip: Option<&Clip>) {
        let next = clip.map(Clip::id);
        if self.clip_id.as_deref() != next {
            self.clip_id = next.map(str::to_owned);
            self.reset_zoom();
            self.pills.cancel_drag();
        }
        if let Some(swing) = clip.and_then(|clip| clip.audio()?.swing()) {
            self.swing_grid = swing.grid;
        }
    }

    /// Draw the Audio Clip controls inside the left column and return any emitted edit.
    pub(crate) fn draw_controls(
        &mut self,
        ui: &mut Ui,
        tempo: f64,
        palette: &Palette,
        frame: &Frame<'_>,
    ) -> Option<Edit> {
        let clip_audio = frame
            .audio_clip
            .and_then(|clip| Some((clip, clip.audio()?)));
        self.sync_clip(clip_audio.map(|(clip, _)| clip));
        let Some((clip, audio)) = clip_audio else {
            Surface::new()
                .inner_margin(Margin::symmetric(6, 4))
                .show(ui, |ui| {
                    heading(ui, "Audio clip");
                    ui.label(RichText::new("No audio clip selected").color(palette.muted));
                });
            return None;
        };
        let edit = ScrollArea::vertical()
            .id_salt(("audio-clip-controls", clip.id()))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Surface::new()
                    .inner_margin(Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.push_id(clip.id(), |ui| {
                            heading(ui, format!("Audio clip {}", clip.id()));
                            ui.add(
                                Label::new(RichText::new(audio.file()).color(palette.muted))
                                    .truncate(),
                            )
                            .on_hover_text(audio.file());
                            ui.add_space(4.0);
                            self.controls_grid(ui, clip, audio, tempo, palette, frame.generation)
                        })
                        .inner
                    })
                    .inner
            })
            .inner;
        self.pills.finish_if_released(ui);
        edit
    }

    /// Draw the full-height cached audio waveform with live playhead, zoom, pan, and fit.
    pub(crate) fn draw_waveform_pane(
        &mut self,
        ui: &mut Ui,
        tempo: f64,
        track: &Track,
        palette: &Palette,
        frame: &Frame<'_>,
    ) -> bool {
        let Some((clip, audio)) = frame
            .audio_clip
            .and_then(|clip| Some((clip, clip.audio()?)))
        else {
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new("Select an audio clip to view waveform").color(palette.muted),
                );
            });
            return false;
        };
        let waveform = Waveform::load(audio, frame.status, frame.handle);
        match waveform {
            Waveform::Missing => {
                ui.centered_and_justified(|ui| {
                    ui.label(RichText::new("Missing media").color(palette.red));
                });
                false
            }
            Waveform::Unavailable => {
                ui.centered_and_justified(|ui| {
                    ui.label(RichText::new("Waveform unavailable").color(palette.muted));
                });
                false
            }
            Waveform::Cached(_) => {
                self.paint_waveform(ui, clip, audio, &waveform, tempo, track, palette, frame)
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "waveform painter reads clip, audio peaks, tempo, track, palette, and frame status"
    )]
    fn paint_waveform(
        &mut self,
        ui: &mut Ui,
        clip: &Clip,
        audio: &AudioClip,
        waveform: &Waveform,
        tempo: f64,
        track: &Track,
        palette: &Palette,
        frame: &Frame<'_>,
    ) -> bool {
        let size = ui.available_size();
        if size.x <= 4.0 || size.y <= 4.0 {
            return false;
        }
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let id = ui.make_persistent_id(("audio-waveform", clip.id()));
        let response = ui
            .interact(rect, id, Sense::click())
            .accessible_name("Audio waveform")
            .on_hover_cursor(CursorIcon::Default);
        self.handle_waveform_input(ui, rect, &response);

        let painter = ui.painter().with_clip_rect(rect);
        painter.rect(
            rect,
            0.0,
            palette.dark_background,
            Stroke::new(1.0, palette.muted),
            StrokeKind::Inside,
        );
        let ruler_rect = Rect::from_min_max(
            rect.min + vec2(1.0, 1.0),
            pos2(
                rect.max.x - 1.0,
                (rect.min.y + RULER_HEIGHT).min(rect.max.y - 1.0),
            ),
        );
        let wave_rect = Rect::from_min_max(
            pos2(rect.min.x + 1.0, ruler_rect.max.y),
            rect.max - vec2(1.0, 1.0),
        );
        if wave_rect.width() <= 2.0 || wave_rect.height() <= 2.0 {
            return response.clicked();
        }

        let pass_beats = clip.first_pass_length().beats().max(f64::EPSILON);
        let view_span = (self.view_end - self.view_start).clamp(1.0 / MAX_ZOOM, 1.0);
        let vis_start_beat = self.view_start * pass_beats;
        let vis_end_beat = self.view_end * pass_beats;
        let beat_to_x = |beat_in_pass: f64| -> f32 {
            let frac = (beat_in_pass / pass_beats - self.view_start) / view_span;
            #[expect(
                clippy::cast_possible_truncation,
                reason = "egui screen coordinates are f32"
            )]
            let x = wave_rect.left() + (frac as f32) * wave_rect.width();
            x
        };

        paint_waveform_ruler(
            &painter,
            ruler_rect,
            wave_rect,
            clip.start().beats(),
            (vis_start_beat, vis_end_beat, 1.0 / view_span),
            &beat_to_x,
            palette,
        );
        self.paint_waveform_body(
            ui,
            &painter,
            rect,
            wave_rect,
            clip,
            audio,
            waveform,
            tempo,
            track,
            (pass_beats, view_span, vis_start_beat, vis_end_beat),
            &beat_to_x,
            palette,
            frame,
        );
        response.clicked()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "waveform body draws peaks, fade envelopes, and live playhead"
    )]
    fn paint_waveform_body(
        &self,
        ui: &Ui,
        painter: &egui::Painter,
        rect: Rect,
        wave_rect: Rect,
        clip: &Clip,
        audio: &AudioClip,
        waveform: &Waveform,
        tempo: f64,
        track: &Track,
        (pass_beats, view_span, vis_start_beat, vis_end_beat): (f64, f64, f64, f64),
        beat_to_x: &impl Fn(f64) -> f32,
        palette: &Palette,
        frame: &Frame<'_>,
    ) {
        painter.hline(
            wave_rect.x_range(),
            wave_rect.center().y,
            Stroke::new(1.0, palette.selection),
        );
        let gain_db = self
            .pills
            .preview_for(ui.make_persistent_id((clip.id(), "audio-gain")))
            .unwrap_or_else(|| audio.gain_db());
        let fade_in = self
            .pills
            .preview_for(ui.make_persistent_id((clip.id(), "audio-fade-in")))
            .unwrap_or_else(|| audio.fade_in());
        let fade_out = self
            .pills
            .preview_for(ui.make_persistent_id((clip.id(), "audio-fade-out")))
            .unwrap_or_else(|| audio.fade_out());
        let curve = audio.curve();
        let source_per_beat = audio.source_seconds_per_beat(tempo);
        let track_colour = palette.track_colour(track.id());
        let ink = if clip.muted() {
            palette.mix(track_colour, 0.35)
        } else {
            track_colour
        };
        let beat_at_x = |x: f32| -> f64 {
            let local = f64::from((x - wave_rect.left()) / wave_rect.width());
            (self.view_start + local * view_span) * pass_beats
        };
        waveform.draw(
            gain_db,
            &painter.with_clip_rect(wave_rect),
            wave_rect,
            ink,
            |x| audio.offset() + beat_at_x(x) * source_per_beat,
            |x| fade_envelope_gain(beat_at_x(x), pass_beats, fade_in, fade_out, curve),
        );
        paint_fade_overlay(
            &painter.with_clip_rect(wave_rect),
            wave_rect,
            pass_beats,
            fade_in,
            fade_out,
            curve,
            beat_to_x,
            palette.dark_foreground,
        );
        let position = frame.status.transport.position;
        if (clip.start().beats()..=clip.end().beats()).contains(&position) {
            let mapped = piano_roll::view::playhead(clip, position);
            let beat_in_pass = mapped - clip.start().beats();
            if beat_in_pass >= vis_start_beat - 1e-6 && beat_in_pass <= vis_end_beat + 1e-6 {
                painter.vline(
                    beat_to_x(beat_in_pass),
                    rect.y_range(),
                    Stroke::new(1.5, palette.accent()),
                );
            }
        }
    }

    fn handle_waveform_input(&mut self, ui: &Ui, rect: Rect, response: &egui::Response) {
        if !ui.is_enabled() {
            return;
        }
        if response.clicked_by(PointerButton::Primary)
            && let Some(pos) = response.interact_pointer_pos()
        {
            let now = ui.ctx().time();
            let is_double = self.last_wave_click.take().is_some_and(|(time, prev)| {
                ui.ctx().options(|options| {
                    now - time < options.input_options.max_double_click_delay
                        && pos.distance(prev) < options.input_options.max_click_dist
                })
            });
            if is_double {
                self.reset_zoom();
            } else {
                self.last_wave_click = Some((now, pos));
            }
        }
        if response.hovered() {
            self.handle_waveform_wheel(ui, rect);
        }
    }

    fn handle_waveform_wheel(&mut self, ui: &Ui, rect: Rect) {
        if rect.width() <= 0.0 {
            return;
        }
        ui.input(|input| {
            let Some(pos) = input.pointer.hover_pos() else {
                return;
            };
            let anchor = f64::from(((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0));
            for event in &input.events {
                let Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } = event
                else {
                    continue;
                };
                if modifiers.ctrl {
                    let points = f64::from(delta.y)
                        * match unit {
                            MouseWheelUnit::Point => 1.0,
                            MouseWheelUnit::Line => 24.0,
                            MouseWheelUnit::Page => f64::from(rect.width()),
                        };
                    self.zoom_around(anchor, (points / 96.0).exp2());
                } else {
                    let dominant = if delta.x.abs() >= delta.y.abs() {
                        delta.x
                    } else {
                        delta.y
                    };
                    let pixels = f64::from(dominant)
                        * match unit {
                            MouseWheelUnit::Point => 1.0,
                            MouseWheelUnit::Line => 36.0,
                            MouseWheelUnit::Page => f64::from(rect.width()),
                        };
                    self.pan_by(-pixels / f64::from(rect.width()));
                }
            }
        });
    }

    fn controls_grid(
        &mut self,
        ui: &mut Ui,
        clip: &Clip,
        audio: &AudioClip,
        tempo: f64,
        palette: &Palette,
        generation: u64,
    ) -> Option<Edit> {
        let pill_w = (ui.available_width() * 0.52).clamp(66.0, 118.0);
        Grid::new("clip-controls")
            .num_columns(2)
            .min_col_width(0.0)
            .spacing(vec2(6.0, 3.0))
            .show(ui, |ui| {
                let a = self.gain_and_offset_rows(ui, clip, audio, pill_w, palette, generation);
                let b = self.pitch_rows(ui, clip.id(), audio, pill_w, palette, generation);
                let c =
                    self.source_tempo_row(ui, clip.id(), audio, tempo, pill_w, palette, generation);
                let d = self.swing_row(ui, clip.id(), audio, pill_w, palette, generation);
                let e = self.fade_in_out_rows(ui, clip, audio, pill_w, palette, generation);
                let f = self.curve_and_crossfade_rows(ui, clip, audio, pill_w, palette, generation);
                let g = self.clip_span_rows(ui, clip, "clip", pill_w, palette, generation);
                a.or(b).or(c).or(d).or(e).or(f).or(g)
            })
            .inner
    }

    fn gain_and_offset_rows(
        &mut self,
        ui: &mut Ui,
        clip: &Clip,
        audio: &AudioClip,
        pill_w: f32,
        palette: &Palette,
        generation: u64,
    ) -> Option<Edit> {
        let clip_id = clip.id();
        let lbl = ui.label("Gain");
        let (_, outcome) = self.pills.show(
            ui,
            ui.make_persistent_id((clip_id, "audio-gain")),
            Some(lbl.id),
            audio.gain_db(),
            CLIP_GAIN,
            PillScale::linear(0.5, 0.05),
            pill_w,
            palette,
            |db| format!("{db:+.2} dB"),
        );
        ui.end_row();
        let gain = pill_edit(
            outcome,
            generation,
            |db| Command::AudioGain {
                clip: clip_id.to_owned(),
                db,
            },
            format!("audio gain {clip_id}"),
            Some(audio.gain_db().to_string()),
            (audio.gain_db().abs() > 1e-9).then(|| Command::AudioGain {
                clip: clip_id.to_owned(),
                db: 0.0,
            }),
        );

        let lbl = ui.label("Source start");
        let max_offset = (audio.seconds() - 0.001).max(0.0);
        let (_, outcome) = self.pills.show(
            ui,
            ui.make_persistent_id((clip_id, "audio-offset")),
            Some(lbl.id),
            audio.offset(),
            0.0..=max_offset,
            PillScale::linear(0.01, 0.001),
            pill_w,
            palette,
            |s| format!("{s:.3} s"),
        );
        ui.end_row();
        let offset = pill_edit(
            outcome,
            generation,
            |seconds| Command::AudioOffset {
                clip: clip_id.to_owned(),
                seconds: seconds.clamp(0.0, max_offset),
            },
            format!("audio offset {clip_id}"),
            Some(audio.offset().to_string()),
            (audio.offset() > 1e-9).then(|| Command::AudioOffset {
                clip: clip_id.to_owned(),
                seconds: 0.0,
            }),
        );
        gain.or(offset)
    }

    fn pitch_rows(
        &mut self,
        ui: &mut Ui,
        clip_id: &str,
        audio: &AudioClip,
        pill_w: f32,
        palette: &Palette,
        generation: u64,
    ) -> Option<Edit> {
        let total_cents = audio.pitch_cents();
        let (semitones, cents) = split_shift(total_cents);
        let lbl = ui.label("Pitch");
        let (_, outcome) = self.pills.show(
            ui,
            ui.make_persistent_id((clip_id, "audio-pitch")),
            Some(lbl.id),
            f64::from(semitones),
            -12.0..=12.0,
            PillScale::integer(8.0),
            pill_w,
            palette,
            |st| format_semitones(round_i32(st)),
        );
        ui.end_row();
        let pitch_prompt = if cents == 0 {
            semitones.to_string()
        } else {
            format!("{semitones} --cents {cents}")
        };
        let pitch = pill_edit(
            outcome,
            generation,
            |st| {
                let clamped = (round_i32(st) * 100 + cents)
                    .clamp(*CLIP_PITCH_CENTS.start(), *CLIP_PITCH_CENTS.end());
                let (st, c) = split_shift(clamped);
                Command::AudioPitch {
                    clip: clip_id.to_owned(),
                    semitones: st,
                    cents: c,
                }
            },
            format!("audio pitch {clip_id}"),
            Some(pitch_prompt),
            (total_cents != 0).then(|| Command::AudioPitch {
                clip: clip_id.to_owned(),
                semitones: 0,
                cents: 0,
            }),
        );

        let lbl = ui.label("Detune");
        let min_c = (*CLIP_PITCH_CENTS.start() - semitones * 100).clamp(-99, 99);
        let max_c = (*CLIP_PITCH_CENTS.end() - semitones * 100).clamp(-99, 99);
        let (_, outcome) = self.pills.show(
            ui,
            ui.make_persistent_id((clip_id, "audio-detune")),
            Some(lbl.id),
            f64::from(cents),
            f64::from(min_c)..=f64::from(max_c),
            PillScale::linear(1.0, 1.0),
            pill_w,
            palette,
            |c| format_cents(round_i32(c)),
        );
        ui.end_row();
        let detune = pill_edit(
            outcome,
            generation,
            |c| {
                let clamped = (semitones * 100 + round_i32(c))
                    .clamp(*CLIP_PITCH_CENTS.start(), *CLIP_PITCH_CENTS.end());
                let (st, c) = split_shift(clamped);
                Command::AudioPitch {
                    clip: clip_id.to_owned(),
                    semitones: st,
                    cents: c,
                }
            },
            format!("audio pitch {clip_id}"),
            Some(format!("{semitones} --cents {cents}")),
            (cents != 0).then(|| Command::AudioPitch {
                clip: clip_id.to_owned(),
                semitones,
                cents: 0,
            }),
        );
        pitch.or(detune)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "source tempo row reads song tempo, audio clip, width, palette, and generation"
    )]
    fn source_tempo_row(
        &mut self,
        ui: &mut Ui,
        clip_id: &str,
        audio: &AudioClip,
        tempo: f64,
        pill_w: f32,
        palette: &Palette,
        generation: u64,
    ) -> Option<Edit> {
        let lbl = ui.label("Source tempo");
        let tempo_id = ui.make_persistent_id((clip_id, "audio-tempo"));
        let dragging_tempo = self.pills.preview_for(tempo_id).is_some();
        let (_, outcome) = self.pills.show(
            ui,
            tempo_id,
            Some(lbl.id),
            audio.source_tempo().unwrap_or(tempo),
            TEMPO,
            PillScale::linear(1.0, 0.1),
            pill_w,
            palette,
            |bpm| {
                if audio.source_tempo().is_some() || dragging_tempo {
                    format!("{bpm:.1} BPM")
                } else {
                    "Native".to_owned()
                }
            },
        );
        ui.end_row();
        pill_edit(
            outcome,
            generation,
            |bpm| Command::AudioSourceTempo {
                clip: clip_id.to_owned(),
                bpm: Some(bpm),
            },
            format!("audio source-tempo {clip_id}"),
            audio.source_tempo().map(|bpm| bpm.to_string()),
            audio.source_tempo().map(|_| Command::AudioSourceTempo {
                clip: clip_id.to_owned(),
                bpm: None,
            }),
        )
    }

    fn swing_row(
        &mut self,
        ui: &mut Ui,
        clip_id: &str,
        audio: &AudioClip,
        pill_w: f32,
        palette: &Palette,
        generation: u64,
    ) -> Option<Edit> {
        let lbl = ui.label("Swing");
        let swing = audio.swing();
        let grid = swing.map_or(self.swing_grid, |s| s.grid);
        let amount = swing.map_or(0.0, |s| s.amount);
        let (grid_clicked, outcome) = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let clicked = ui
                    .button(grid.name())
                    .on_hover_text("Toggle swing grid (1/16 or 1/8)")
                    .clicked();
                let (_, outcome) = self.pills.show(
                    ui,
                    ui.make_persistent_id((clip_id, "audio-swing")),
                    Some(lbl.id),
                    amount,
                    0.0..=100.0,
                    PillScale::linear(5.0, 1.0),
                    (pill_w - 42.0).max(44.0),
                    palette,
                    |v| {
                        if v <= 0.0 {
                            "Off".to_owned()
                        } else {
                            format!("{v:.0}%")
                        }
                    },
                );
                (clicked, outcome)
            })
            .inner;
        ui.end_row();
        let grid_edit = if grid_clicked {
            let next_grid = match grid {
                SwingGrid::Sixteenth => SwingGrid::Eighth,
                SwingGrid::Eighth => SwingGrid::Sixteenth,
            };
            self.swing_grid = next_grid;
            (amount > 0.0).then(|| {
                Edit::Parameters(
                    Command::AudioSwing {
                        clip: clip_id.to_owned(),
                        grid: next_grid,
                        amount,
                    }
                    .into(),
                    generation,
                )
            })
        } else {
            None
        };
        let swing_edit = pill_edit(
            outcome,
            generation,
            |amount| Command::AudioSwing {
                clip: clip_id.to_owned(),
                grid,
                amount,
            },
            format!("audio swing {clip_id}"),
            Some(format!("--grid {} --amount {amount}", grid.name())),
            swing.map(|_| Command::AudioSwing {
                clip: clip_id.to_owned(),
                grid,
                amount: 0.0,
            }),
        );
        grid_edit.or(swing_edit)
    }

    fn fade_in_out_rows(
        &mut self,
        ui: &mut Ui,
        clip: &Clip,
        audio: &AudioClip,
        pill_w: f32,
        palette: &Palette,
        generation: u64,
    ) -> Option<Edit> {
        let clip_id = clip.id();
        let single_pass = clip.loops() == 1;
        let max_in =
            (clip.length().beats() - if single_pass { audio.fade_out() } else { 0.0 }).max(0.0);
        let lbl = ui.label("Fade in");
        let (_, outcome) = self.pills.show(
            ui,
            ui.make_persistent_id((clip_id, "audio-fade-in")),
            Some(lbl.id),
            audio.fade_in(),
            0.0..=max_in,
            PillScale::linear(0.25, 0.05),
            pill_w,
            palette,
            beat_length,
        );
        ui.end_row();
        let fade_in = pill_edit(
            outcome,
            generation,
            |beats| Command::AudioFade {
                clip: clip_id.to_owned(),
                fade_in: Some(beats),
                fade_out: None,
                curve: None,
            },
            format!("audio fade {clip_id} --in"),
            Some(audio.fade_in().to_string()),
            (audio.fade_in() > 1e-9).then(|| Command::AudioFade {
                clip: clip_id.to_owned(),
                fade_in: Some(0.0),
                fade_out: None,
                curve: None,
            }),
        );

        let max_out =
            (clip.length().beats() - if single_pass { audio.fade_in() } else { 0.0 }).max(0.0);
        let lbl = ui.label("Fade out");
        let (_, outcome) = self.pills.show(
            ui,
            ui.make_persistent_id((clip_id, "audio-fade-out")),
            Some(lbl.id),
            audio.fade_out(),
            0.0..=max_out,
            PillScale::linear(0.25, 0.05),
            pill_w,
            palette,
            beat_length,
        );
        ui.end_row();
        let fade_out = pill_edit(
            outcome,
            generation,
            |beats| Command::AudioFade {
                clip: clip_id.to_owned(),
                fade_in: None,
                fade_out: Some(beats),
                curve: None,
            },
            format!("audio fade {clip_id} --out"),
            Some(audio.fade_out().to_string()),
            (audio.fade_out() > 1e-9).then(|| Command::AudioFade {
                clip: clip_id.to_owned(),
                fade_in: None,
                fade_out: Some(0.0),
                curve: None,
            }),
        );
        fade_in.or(fade_out)
    }

    fn curve_and_crossfade_rows(
        &mut self,
        ui: &mut Ui,
        clip: &Clip,
        audio: &AudioClip,
        pill_w: f32,
        palette: &Palette,
        generation: u64,
    ) -> Option<Edit> {
        let clip_id = clip.id();
        ui.label("Curve");
        let curve = ui
            .button(curve_name(audio.curve()))
            .on_hover_text("Cycle fade curve")
            .clicked()
            .then(|| {
                let next = match audio.curve() {
                    FadeCurve::EqualPower => FadeCurve::Linear,
                    FadeCurve::Linear => FadeCurve::Exponential,
                    FadeCurve::Exponential => FadeCurve::EqualPower,
                };
                Edit::Parameters(
                    Command::AudioFade {
                        clip: clip_id.to_owned(),
                        fade_in: None,
                        fade_out: None,
                        curve: Some(next),
                    }
                    .into(),
                    generation,
                )
            });
        ui.end_row();

        let lbl = ui.label("Crossfade");
        let (_, outcome) = self.pills.show(
            ui,
            ui.make_persistent_id((clip_id, "audio-crossfade")),
            Some(lbl.id),
            audio.crossfade(),
            0.0..=clip.length().beats(),
            PillScale::linear(0.25, 0.05),
            pill_w,
            palette,
            beat_length,
        );
        ui.end_row();
        let xfade = pill_edit(
            outcome,
            generation,
            |beats| Command::AudioCrossfade {
                clip: clip_id.to_owned(),
                beats,
            },
            format!("audio crossfade {clip_id}"),
            Some(audio.crossfade().to_string()),
            (audio.crossfade() > 1e-9).then(|| Command::AudioCrossfade {
                clip: clip_id.to_owned(),
                beats: 0.0,
            }),
        );
        curve.or(xfade)
    }

    fn clip_span_rows(
        &mut self,
        ui: &mut Ui,
        clip: &Clip,
        scope: &str,
        pill_w: f32,
        palette: &Palette,
        generation: u64,
    ) -> Option<Edit> {
        let clip_id = clip.id();
        let lbl = ui.label("Loops");
        let (_, outcome) = self.pills.show(
            ui,
            ui.make_persistent_id((clip_id, scope, "loops")),
            Some(lbl.id),
            f64::from(clip.loops()),
            1.0..=f64::from(*CLIP_LOOPS.end()),
            PillScale::integer(8.0),
            pill_w,
            palette,
            |v| format!("×{}", round_u32(v)),
        );
        ui.end_row();
        let loops = pill_edit(
            outcome,
            generation,
            |v| Command::ClipLoop {
                clip: clip_id.to_owned(),
                count: round_u32(v).clamp(*CLIP_LOOPS.start(), *CLIP_LOOPS.end()),
            },
            format!("clip loop {clip_id}"),
            Some(clip.loops().to_string()),
            (clip.loops() != 1).then(|| Command::ClipLoop {
                clip: clip_id.to_owned(),
                count: 1,
            }),
        );

        let lbl = ui.label("Span");
        let max_span = Clip::max_span(clip.length()).beats();
        let (_, outcome) = self.pills.show(
            ui,
            ui.make_persistent_id((clip_id, scope, "span")),
            Some(lbl.id),
            clip.span().beats(),
            0.25..=max_span,
            PillScale::linear(1.0, 0.25),
            pill_w,
            palette,
            beat_length,
        );
        ui.end_row();
        let span = pill_edit_opt(
            outcome,
            generation,
            |beats| {
                Ticks::try_from(beats).ok().map(|span| Command::ClipSpan {
                    clip: clip_id.to_owned(),
                    span,
                })
            },
            format!("clip span {clip_id}"),
            Some(clip.span().beats().to_string()),
            (clip.span() != clip.length()).then(|| Command::ClipSpan {
                clip: clip_id.to_owned(),
                span: clip.length(),
            }),
        );

        ui.label("Mute");
        let mute_text = if clip.muted() {
            RichText::new("Muted").color(palette.yellow)
        } else {
            RichText::new("Off")
        };
        let mute = ui.button(mute_text).clicked().then(|| {
            Edit::Parameters(
                Command::ClipMute {
                    clip: clip_id.to_owned(),
                    on: Some(!clip.muted()),
                }
                .into(),
                generation,
            )
        });
        ui.end_row();
        loops.or(span).or(mute)
    }

    /// Draw the compact MIDI clip properties summary beside the Piano Roll.
    pub(crate) fn draw_midi_summary(
        &mut self,
        ui: &mut Ui,
        clip: Option<&Clip>,
        bar: f64,
        palette: &Palette,
        generation: u64,
    ) -> Option<Edit> {
        let Some(clip) = clip else {
            Surface::new()
                .inner_margin(Margin::symmetric(6, 4))
                .show(ui, |ui| {
                    heading(ui, "MIDI clip");
                    let bar_num = bar_number(bar);
                    ui.label(RichText::new(format!("Empty bar {bar_num}")).color(palette.muted));
                });
            return None;
        };
        let clip_id = clip.id();
        let pill_w = (ui.available_width() * 0.48).clamp(52.0, 88.0);
        let edit = ScrollArea::vertical()
            .id_salt(("midi-clip-summary", clip_id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Surface::new()
                    .inner_margin(Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.push_id(("midi", clip_id), |ui| {
                            heading(ui, format!("MIDI clip {clip_id}"));
                            ui.add_space(4.0);
                            Grid::new("midi-clip-props")
                                .num_columns(2)
                                .min_col_width(0.0)
                                .spacing(vec2(6.0, 3.0))
                                .show(ui, |ui| {
                                    ui.label("Start");
                                    let start_beats = clip.start().beats();
                                    let start_bar = bar_number(start_beats);
                                    ui.label(format!("Bar {start_bar} ({start_beats})"));
                                    ui.end_row();

                                    ui.label("Length");
                                    ui.label(beat_length(clip.length().beats()));
                                    ui.end_row();

                                    let edit = self.clip_span_rows(
                                        ui, clip, "midi", pill_w, palette, generation,
                                    );

                                    ui.label("Notes");
                                    ui.label(clip.notes().len().to_string());
                                    ui.end_row();
                                    edit
                                })
                                .inner
                        })
                        .inner
                    })
                    .inner
            })
            .inner;
        self.pills.finish_if_released(ui);
        edit
    }
}

fn paint_waveform_ruler(
    painter: &egui::Painter,
    ruler_rect: Rect,
    wave_rect: Rect,
    clip_start_beat: f64,
    (vis_start_beat, vis_end_beat, zoom): (f64, f64, f64),
    beat_to_x: &impl Fn(f64) -> f32,
    palette: &Palette,
) {
    painter.rect_filled(ruler_rect, 0.0, palette.darker_background);
    painter.hline(
        ruler_rect.x_range(),
        ruler_rect.bottom(),
        Stroke::new(1.0, palette.selection),
    );
    let px_per_beat = f64::from(wave_rect.width()) / (vis_end_beat - vis_start_beat).max(1e-6);
    let beat_step = grid_beat_step(px_per_beat);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "grid step indices fit comfortably in i64"
    )]
    let first_idx = (vis_start_beat / beat_step).floor() as i64;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "grid step indices fit comfortably in i64"
    )]
    let last_idx = ((vis_end_beat + 1e-6) / beat_step).floor() as i64;
    for idx in first_idx..=last_idx {
        let beat = idx as f64 * beat_step;
        if beat < vis_start_beat - 1e-6 {
            continue;
        }
        let x = beat_to_x(beat);
        let song_beat = clip_start_beat + beat;
        let rem = song_beat.rem_euclid(4.0);
        let is_bar = rem < 1e-6 || (4.0 - rem) < 1e-6;
        let line_color = if is_bar {
            palette.muted
        } else {
            palette.selection
        };
        painter.vline(x, wave_rect.y_range(), Stroke::new(1.0, line_color));
        let is_whole_beat = (song_beat - song_beat.round()).abs() < 1e-6;
        if is_bar || (is_whole_beat && px_per_beat >= 36.0) {
            let bar = bar_number(song_beat);
            let beat_in_bar = round_u32(rem.floor().min(3.0)) + 1;
            let label = if is_bar {
                format!("{bar}")
            } else {
                format!("{bar}.{beat_in_bar}")
            };
            painter.text(
                pos2(x + 3.0, ruler_rect.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::monospace(10.0),
                palette.dark_foreground,
            );
        }
    }
    if zoom > 1.01 {
        painter.text(
            pos2(ruler_rect.right() - 4.0, ruler_rect.center().y),
            Align2::RIGHT_CENTER,
            format!("{zoom:.1}×"),
            FontId::monospace(10.0),
            palette.dark_foreground,
        );
    }
}

fn pill_edit(
    outcome: PillOutcome,
    generation: u64,
    build: impl FnOnce(f64) -> Command,
    prefix: String,
    value: Option<String>,
    reset_command: Option<Command>,
) -> Option<Edit> {
    pill_edit_opt(
        outcome,
        generation,
        |v| Some(build(v)),
        prefix,
        value,
        reset_command,
    )
}

fn pill_edit_opt(
    outcome: PillOutcome,
    generation: u64,
    build: impl FnOnce(f64) -> Option<Command>,
    prefix: String,
    value: Option<String>,
    reset_command: Option<Command>,
) -> Option<Edit> {
    match outcome {
        PillOutcome::None => None,
        PillOutcome::Commit(val) => {
            build(val).map(|command| Edit::Parameters(command.into(), generation))
        }
        PillOutcome::Prompt { rect, pos, time } => Some(Edit::Prompt {
            prefix,
            value,
            generation: Some(generation),
            reset: Some(PillReset {
                rect,
                pos,
                time,
                command: reset_command,
                generation: Some(generation),
                second_down: false,
            }),
        }),
        PillOutcome::PromptKeyboard => Some(Edit::Prompt {
            prefix,
            value,
            generation: Some(generation),
            reset: None,
        }),
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "pitch and detune pills are clamped well within i32 range"
)]
fn round_i32(value: f64) -> i32 {
    value.round() as i32
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "loop and beat counts are non-negative bounded integers"
)]
fn round_u32(value: f64) -> u32 {
    value.round().max(0.0) as u32
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "bar number is non-negative"
)]
fn bar_number(beats: f64) -> u64 {
    (beats / 4.0).floor().max(0.0) as u64 + 1
}

fn format_semitones(st: i32) -> String {
    if st > 0 {
        format!("+{st} st")
    } else {
        format!("{st} st")
    }
}

fn format_cents(c: i32) -> String {
    if c > 0 {
        format!("+{c} c")
    } else {
        format!("{c} c")
    }
}

fn beat_length(beats: f64) -> String {
    let unit = if (beats - 1.0).abs() < f64::EPSILON {
        "beat"
    } else {
        "beats"
    };
    format!("{beats} {unit}")
}

fn grid_beat_step(px_per_beat: f64) -> f64 {
    if px_per_beat >= 180.0 {
        0.25
    } else if px_per_beat >= 80.0 {
        0.5
    } else if px_per_beat >= 24.0 {
        1.0
    } else if px_per_beat >= 6.0 {
        4.0
    } else {
        8.0
    }
}

fn fade_curve_gain(progress: f64, curve: FadeCurve) -> f32 {
    let t = progress.clamp(0.0, 1.0);
    let gain = match curve {
        FadeCurve::Linear => t,
        FadeCurve::EqualPower => (t * std::f64::consts::FRAC_PI_2).sin(),
        FadeCurve::Exponential => t * t,
    };
    #[expect(clippy::cast_possible_truncation, reason = "gain is in 0..=1")]
    let g = gain as f32;
    g
}

fn fade_envelope_gain(
    beat_in_pass: f64,
    pass_beats: f64,
    fade_in: f64,
    fade_out: f64,
    curve: FadeCurve,
) -> f32 {
    let mut gain = 1.0_f32;
    if fade_in > 0.0 && beat_in_pass < fade_in {
        gain *= fade_curve_gain(beat_in_pass / fade_in, curve);
    }
    if fade_out > 0.0 && beat_in_pass > pass_beats - fade_out {
        gain *= fade_curve_gain((pass_beats - beat_in_pass) / fade_out, curve);
    }
    gain
}

#[expect(
    clippy::too_many_arguments,
    reason = "fade overlay paints both fade-in and fade-out curves inside wave_rect"
)]
fn paint_fade_overlay(
    painter: &egui::Painter,
    wave_rect: Rect,
    pass_beats: f64,
    fade_in: f64,
    fade_out: f64,
    curve: FadeCurve,
    beat_to_x: &impl Fn(f64) -> f32,
    color: egui::Color32,
) {
    let stroke = Stroke::new(1.0, color);
    if fade_in > 0.0 {
        let steps = 24;
        let points = (0..=steps)
            .map(|i| {
                let frac = f64::from(i) / f64::from(steps);
                let g = fade_curve_gain(frac, curve);
                pos2(
                    beat_to_x(frac * fade_in),
                    wave_rect.bottom() - g * wave_rect.height(),
                )
            })
            .collect();
        painter.add(Shape::line(points, stroke));
    }
    if fade_out > 0.0 {
        let steps = 24;
        let start = (pass_beats - fade_out).max(0.0);
        let points = (0..=steps)
            .map(|i| {
                let frac = f64::from(i) / f64::from(steps);
                let g = fade_curve_gain(1.0 - frac, curve);
                pos2(
                    beat_to_x(start + frac * fade_out),
                    wave_rect.bottom() - g * wave_rect.height(),
                )
            })
            .collect();
        painter.add(Shape::line(points, stroke));
    }
}
