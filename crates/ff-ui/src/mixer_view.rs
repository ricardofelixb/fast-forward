use egui::{Align, Label, Layout, Rect, Response, RichText, ScrollArea, TextStyle, Ui, vec2};
use ff_core::{Command, Master, Project, Return, Track};
use ff_dsp::MeterReading;

use crate::{Palette, keys::MixerKey, piano_roll::outline};

mod meter;
pub(crate) use meter::{StereoMeter, reduction};

const STRIP_CHARS: f32 = 12.0;

#[derive(Debug, Default)]
pub(crate) struct Mixer {
    selected: Option<String>,
    row: usize,
    first: usize,
}

#[derive(Clone, Copy)]
enum Strip<'a> {
    Track(&'a Track),
    Return(&'a Return),
    Master(&'a Master),
}

impl<'a> Strip<'a> {
    fn id(self) -> &'a str {
        match self {
            Self::Track(track) => track.id(),
            Self::Return(ret) => ret.id(),
            Self::Master(_) => "master",
        }
    }

    fn volume(self) -> f64 {
        match self {
            Self::Track(track) => track.volume_db(),
            Self::Return(ret) => ret.volume_db(),
            Self::Master(master) => master.volume_db,
        }
    }

    fn last_row(self, project: &Project) -> usize {
        match self {
            Self::Track(_) => 1 + project.returns().len(),
            Self::Return(_) => 1,
            Self::Master(_) => 0,
        }
    }

    fn pan(self) -> Option<f64> {
        match self {
            Self::Track(track) => Some(track.pan()),
            Self::Return(ret) => Some(ret.pan()),
            Self::Master(_) => None,
        }
    }
}

fn strips(project: &Project) -> impl Iterator<Item = Strip<'_>> + Clone {
    project
        .tracks()
        .iter()
        .map(|track| Strip::Track(track))
        .chain(project.returns().iter().map(|ret| Strip::Return(ret)))
        .chain([Strip::Master(project.master())])
}

impl Mixer {
    pub(crate) fn select_armed(&mut self, armed: Option<&str>) {
        self.selected = armed.map(str::to_owned);
        self.row = 0;
    }

    fn selected(&self, project: &Project) -> usize {
        strips(project)
            .position(|strip| Some(strip.id()) == self.selected.as_deref())
            .unwrap_or(0)
    }

    pub(crate) fn key(&mut self, project: &Project, key: MixerKey) -> Option<Command> {
        let selected = self.selected(project);
        let strip = strips(project).nth(selected)?;
        self.row = self.row.min(strip.last_row(project));
        match key {
            MixerKey::Strip(delta) => {
                let next = selected.checked_add_signed(isize::from(delta))?;
                let strip = strips(project).nth(next)?;
                self.selected = Some(strip.id().to_owned());
                self.row = self.row.min(strip.last_row(project));
                if let Strip::Track(track) = strip {
                    return Some(Command::TrackArm {
                        track: track.id().to_owned(),
                    });
                }
                None
            }
            MixerKey::Row(delta) => {
                self.row = self
                    .row
                    .saturating_add_signed(isize::from(delta))
                    .min(strip.last_row(project));
                None
            }
            MixerKey::Step(delta) => adjust(project, strip, self.row, Some(delta)),
            MixerKey::Reset => adjust(project, strip, self.row, None),
            MixerKey::Mute => match strip {
                Strip::Track(track) => Some(Command::TrackMute {
                    track: track.id().to_owned(),
                    on: None,
                }),
                Strip::Return(ret) => Some(Command::ReturnMute {
                    ret: ret.id().to_owned(),
                    on: None,
                }),
                Strip::Master(_) => None,
            },
            MixerKey::Solo if let Strip::Track(track) = strip => Some(Command::TrackSolo {
                track: track.id().to_owned(),
                on: None,
            }),
            MixerKey::Limiter if matches!(strip, Strip::Master(_)) => {
                Some(Command::MasterLimiter { on: None })
            }
            MixerKey::AddReturn => Some(Command::ReturnAdd {
                name: None,
                effect: Some("reverb".into()),
            }),
            MixerKey::Solo | MixerKey::Limiter => None,
        }
    }

    pub(crate) fn draw(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        meters: &MeterReading,
        palette: &Palette,
        char_width: f32,
        focused: bool,
    ) {
        ui.label("Mixer");
        let width = STRIP_CHARS * char_width;
        let selected = self.selected(project);
        if let Some(strip) = strips(project).nth(selected) {
            self.row = self.row.min(strip.last_row(project));
        }
        let master = project.tracks().len() + project.returns().len();
        ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let available = ui.available_width();
                let master_width = width.min(available);
                #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "only whole strips fit in the nonnegative space to the left of master")]
                let visible = (((available - master_width) / width) as usize).min(master);
                self.first = self.first.min(master - visible);
                if selected < master && visible > 0 {
                    self.first = self.first.clamp((selected + 1).saturating_sub(visible), selected);
                }
                let paint = StripPaint { project, meters, palette, row: self.row };
                for (offset, strip) in strips(project).skip(self.first).take(visible).enumerate() {
                    paint.draw(ui, strip, width, focused && self.first + offset == selected);
                }
                ui.add_space((ui.available_width() - master_width).max(0.0));
                paint.draw(ui, Strip::Master(project.master()), master_width, focused && selected == master);
            });
        });
    }
}

fn adjust(project: &Project, strip: Strip<'_>, row: usize, step: Option<f64>) -> Option<Command> {
    let id = || strip.id().to_owned();
    Some(match row {
        0 => {
            let db = step.map_or(0.0, |delta| strip.volume() + delta);
            match strip {
                Strip::Track(_) => Command::TrackVolume { track: id(), db },
                Strip::Return(_) => Command::ReturnVolume { ret: id(), db },
                Strip::Master(_) => Command::MasterVolume { db },
            }
        }
        1 => {
            let current = strip.pan()?;
            let pan = step.map_or(0.0, |delta| delta.mul_add(0.1, current));
            match strip {
                Strip::Track(_) => Command::TrackPan { track: id(), pan },
                Strip::Return(_) => Command::ReturnPan { ret: id(), pan },
                Strip::Master(_) => return None,
            }
        }
        _ => {
            let Strip::Track(track) = strip else {
                return None;
            };
            let ret = project.returns().get(row - 2)?;
            let level = send_level(track, ret);
            if let Some(delta) = step {
                let db = match level {
                    Some(level) => level + delta,
                    None if delta > 0.0 => -12.0,
                    None => return None,
                };
                Command::SendSet {
                    track: id(),
                    ret: ret.id().to_owned(),
                    db,
                }
            } else if level.is_some() {
                Command::SendRemove {
                    track: id(),
                    ret: ret.id().to_owned(),
                }
            } else {
                return None;
            }
        }
    })
}

struct StripPaint<'a> {
    project: &'a Project,
    meters: &'a MeterReading,
    palette: &'a Palette,
    row: usize,
}

impl StripPaint<'_> {
    fn draw(&self, ui: &mut Ui, strip: Strip<'_>, width: f32, focused: bool) {
        let pane =
            ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Center), |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.x = 4.0;
                let opacity = ui.opacity();
                let name = match strip {
                    Strip::Track(track) => {
                        if !self.project.audible(track) {
                            ui.multiply_opacity(0.5);
                        }
                        track.name()
                    }
                    Strip::Return(ret) => ret.name(),
                    Strip::Master(_) => "Output",
                };
                text(ui, strip.id());
                text(ui, name);
                let level = if matches!(strip, Strip::Master(_)) {
                    Some(&self.meters.master)
                } else {
                    self.meters
                        .strips
                        .iter()
                        .find(|level| level.id == strip.id())
                };
                let meter = StereoMeter::new(level);
                let height = ui.text_style_height(&TextStyle::Monospace) * 3.0;
                meter.draw(ui, vec2(width * 0.32, height), true, self.palette);
                text(ui, meter.peak_label());

                let volume = text(ui, format!("{:.1} dB", strip.volume())).rect;
                let pan = strip.pan().map(|pan| text(ui, pan_label(pan)).rect);
                ui.horizontal(|ui| {
                    ui.set_opacity(opacity);
                    match strip {
                        Strip::Track(track) => {
                            self.flag(ui, "M", track.muted());
                            self.flag(ui, "S", track.soloed());
                        }
                        Strip::Return(ret) => self.flag(ui, "M", ret.muted()),
                        Strip::Master(master) => self.flag(ui, "LIM", master.limiter),
                    }
                });
                let mut row = if self.row == 1 {
                    pan.unwrap_or(volume)
                } else {
                    volume
                };
                if let Strip::Track(track) = strip {
                    for (index, ret) in self.project.returns().iter().enumerate() {
                        let label = send_level(track, ret)
                            .map_or_else(|| "–".into(), |db| format!("{} {db:.1}", ret.id()));
                        let response = text(ui, label);
                        if self.row == index + 2 {
                            row = response.rect;
                        }
                    }
                } else if matches!(strip, Strip::Master(_))
                    && let Some(db) = reduction(self.meters)
                {
                    text(ui, format!("{db:.1} dB"));
                }
                row
            });
        let rect = pane.response.rect;
        ui.painter()
            .vline(rect.right(), rect.y_range(), (1.0, self.palette.selection));
        if focused {
            outline(ui, rect, self.palette);
            let row = Rect::from_min_max(
                egui::pos2(rect.left() + 2.0, pane.inner.top()),
                egui::pos2(rect.right() - 2.0, pane.inner.bottom()),
            );
            outline(ui, row, self.palette);
            ui.scroll_to_rect(row, None);
        }
    }

    fn flag(&self, ui: &mut Ui, label: &str, on: bool) {
        let color = if on {
            self.palette.accent()
        } else {
            self.palette.dark_foreground
        };
        text(ui, RichText::new(label).color(color));
    }
}

fn text(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> Response {
    ui.add(Label::new(text).truncate().selectable(false))
}

fn send_level(track: &Track, ret: &Return) -> Option<f64> {
    track
        .sends()
        .iter()
        .find(|send| send.return_id() == ret.id())
        .map(ff_core::Send::level_db)
}

fn pan_label(pan: f64) -> String {
    let percent = (pan.abs() * 100.0).round();
    if percent == 0.0 {
        return "C".into();
    }
    let side = if pan.is_sign_negative() { 'L' } else { 'R' };
    format!("{percent:.0}{side}")
}

#[cfg(test)]
mod tests {
    use egui::Shape;
    use egui_kittest::{Harness, kittest::Queryable};
    use ff_dsp::StripLevel;

    use super::*;

    fn meter_reading() -> MeterReading {
        MeterReading {
            strips: vec![StripLevel {
                id: "t1".into(),
                left: 10.0_f32.powf(-6.0 / 20.0),
                right: 0.0,
            }],
            master: StripLevel {
                id: "master".into(),
                left: 0.1,
                right: 1.0,
            },
            reduction_db: -2.4,
        }
    }

    #[test]
    fn paints_stereo_peaks_and_limiter_reduction_from_a_stub_reading() {
        let palette = Palette::default();
        let meters = meter_reading();
        let mut project = ff_core::Document::new(Project::new("Mixer"));
        let command = ff_core::Command::parse_text("track add", &["Lead"]).unwrap();
        project.execute(command).unwrap();
        let project = project.project();
        let mut mixer = Mixer::default();
        let ui = Harness::new_ui(|ui| {
            mixer.draw(ui, project, &meters, &palette, 8.0, true);
        });
        ui.get_by_label("-6.0 dBFS");
        ui.get_by_label("-2.4 dB");
        for color in [palette.green, palette.yellow, palette.red] {
            assert_eq!(
                ui.output()
                    .shapes
                    .iter()
                    .filter(|item| {
                        matches!(&item.shape, Shape::Rect(rect) if rect.fill == color)
                    })
                    .count(),
                1
            );
        }
    }
}
