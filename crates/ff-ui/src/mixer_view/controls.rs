use ff_core::{Command, LIMITER_GAIN, PAN, Project, Return, VOLUME};

use super::{Mixer, Strip, strips};
use crate::keys::MixerKey;

impl Mixer {
    pub(crate) fn key(
        &mut self,
        project: &Project,
        selected: &str,
        key: MixerKey,
    ) -> Option<Command> {
        let strip = strips(project).nth(Self::selected(project, selected))?;
        self.row = self.row.min(strip.last_row(project));
        match key {
            MixerKey::Row(delta) => {
                self.row = self
                    .row
                    .saturating_add_signed(isize::from(delta))
                    .min(strip.last_row(project));
                None
            }
            MixerKey::Step(delta) => {
                let control = self.control(project, strip)?;
                control.command(strip, Some(control.step(control.value(strip), delta)?))
            }
            MixerKey::Reset => self.control(project, strip)?.command(strip, None),
            MixerKey::AddReturn => Some(Command::ReturnAdd {
                name: None,
                effect: Some("reverb".into()),
            }),
            MixerKey::RemoveStrip => match strip {
                Strip::Track(track) => Some(Command::TrackRemove {
                    track: track.id().to_owned(),
                }),
                Strip::Return(ret) => Some(Command::ReturnRemove {
                    ret: ret.id().to_owned(),
                }),
                Strip::Master(_) => None,
            },
            key => strip.toggle(key),
        }
    }

    fn control<'a>(&self, project: &'a Project, strip: Strip<'_>) -> Option<Control<'a>> {
        match self.row {
            0 => Some(Control::Volume),
            1 => Some(strip.secondary_control()),
            row => project.returns().get(row - 2).map(|ret| Control::Send(ret)),
        }
    }
}

impl Strip<'_> {
    pub(super) fn toggle(self, key: MixerKey) -> Option<Command> {
        match (key, self) {
            (MixerKey::Mute, Self::Track(track)) => Some(Command::TrackMute {
                track: track.id().to_owned(),
                on: None,
            }),
            (MixerKey::Mute, Self::Return(ret)) => Some(Command::ReturnMute {
                ret: ret.id().to_owned(),
                on: None,
            }),
            (MixerKey::Solo, Self::Track(track)) => Some(Command::TrackSolo {
                track: track.id().to_owned(),
                on: None,
            }),
            (MixerKey::Limiter, Self::Master(_)) => Some(Command::MasterLimiter {
                on: None,
                gain_db: None,
            }),
            _ => None,
        }
    }
}

const NEW_SEND_DB: f64 = -12.0;

#[derive(Clone, Copy)]
pub(crate) enum Control<'a> {
    Volume,
    Pan,
    Drive,
    Send(&'a Return),
}

impl Control<'_> {
    pub(crate) fn value(self, strip: Strip<'_>) -> Option<f64> {
        match (self, strip) {
            (Self::Volume, _) => Some(strip.volume()),
            (Self::Pan, _) => strip.pan(),
            (Self::Drive, Strip::Master(master)) => Some(master.limiter_gain_db),
            (Self::Send(ret), Strip::Track(track)) => track
                .sends()
                .iter()
                .find(|send| send.return_id() == ret.id())
                .map(ff_core::Send::level_db),
            (Self::Send(_) | Self::Drive, _) => None,
        }
    }

    pub(super) fn step(self, value: Option<f64>, delta: f64) -> Option<f64> {
        match (self, value) {
            (Self::Pan, Some(pan)) => Some(step_pan(pan, delta)),
            (_, Some(db)) => Some(self.clamp_gain(db + delta)),
            (Self::Send(_), None) if delta > 0.0 => Some(NEW_SEND_DB),
            _ => None,
        }
    }

    pub(super) fn dragged(self, value: Option<f64>, delta: egui::Vec2) -> f64 {
        let start = value.unwrap_or(NEW_SEND_DB);
        match self {
            Self::Pan => clamp_pan(start + f64::from(delta.x) / 100.0),
            _ => self.clamp_gain(start - f64::from(delta.y) / 4.0),
        }
    }

    pub(crate) fn command(self, strip: Strip<'_>, value: Option<f64>) -> Option<Command> {
        let id = || strip.id().to_owned();
        let v = value.unwrap_or(0.0);
        Some(match (self, strip) {
            (Self::Volume, Strip::Track(_)) => Command::TrackVolume { track: id(), db: v },
            (Self::Volume, Strip::Return(_)) => Command::ReturnVolume { ret: id(), db: v },
            (Self::Volume, Strip::Master(_)) => Command::MasterVolume { db: v },
            (Self::Drive, Strip::Master(_)) => Command::MasterLimiter {
                on: None,
                gain_db: Some(v),
            },
            (Self::Pan, Strip::Track(_)) => Command::TrackPan {
                track: id(),
                pan: v,
            },
            (Self::Pan, Strip::Return(_)) => Command::ReturnPan { ret: id(), pan: v },
            (Self::Send(ret), Strip::Track(_)) => match value {
                Some(db) => Command::SendSet {
                    track: id(),
                    ret: ret.id().to_owned(),
                    db,
                },
                None => Command::SendRemove {
                    track: id(),
                    ret: ret.id().to_owned(),
                },
            },
            _ => return None,
        })
    }

    fn clamp_gain(self, db: f64) -> f64 {
        let range = if matches!(self, Self::Drive) {
            LIMITER_GAIN
        } else {
            VOLUME
        };
        db.clamp(*range.start(), *range.end())
    }
}

fn clamp_pan(pan: f64) -> f64 {
    pan.clamp(*PAN.start(), *PAN.end())
}

pub(crate) fn step_pan(pan: f64, delta: f64) -> f64 {
    // Step in tenths so starting on a tenth reaches the end stops exactly.
    clamp_pan((pan * 10.0 + delta) / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::Document;

    #[test]
    fn every_mixer_row_has_a_cli_edit_and_discoverable_automation() {
        let mut doc = Document::new(Project::new("Mixer audit"));
        doc.execute(Command::parse_text("track add", &["Lead"]).unwrap())
            .unwrap();
        doc.execute(Command::parse_text("return add", &["Echo"]).unwrap())
            .unwrap();
        let project = doc.project().clone();
        for strip in strips(&project) {
            let owner = strip.id();
            for row in 0..=strip.last_row(&project) {
                let mixer = Mixer {
                    row,
                    ..Mixer::default()
                };
                let control = mixer.control(&project, strip).unwrap();
                let value = if matches!(control, Control::Drive) {
                    1.0
                } else {
                    -0.5
                };
                let ui_edit = control.command(strip, Some(value)).unwrap();
                let text = value.to_string();
                let value = text.as_str();
                let (target, cli, args) = match (control, strip) {
                    (Control::Volume, Strip::Track(_)) => {
                        ("volume".into(), "track volume", vec![owner, value])
                    }
                    (Control::Volume, Strip::Return(_)) => {
                        ("volume".into(), "return volume", vec![owner, value])
                    }
                    (Control::Volume, Strip::Master(_)) => {
                        ("volume".into(), "master volume", vec![value])
                    }
                    (Control::Pan, Strip::Track(_)) => {
                        ("pan".into(), "track pan", vec![owner, value])
                    }
                    (Control::Pan, Strip::Return(_)) => {
                        ("pan".into(), "return pan", vec![owner, value])
                    }
                    (Control::Drive, Strip::Master(_)) => (
                        "limiter.gain".into(),
                        "master limiter",
                        vec!["--gain-db", "1"],
                    ),
                    (Control::Send(ret), Strip::Track(_)) => (
                        format!("send.{}", ret.id()),
                        "send set",
                        vec![owner, ret.id(), value],
                    ),
                    _ => panic!("unexpected control on {owner}"),
                };
                let cli_edit = Command::parse_text(cli, &args).unwrap();
                assert_eq!(
                    serde_json::to_value(&cli_edit).unwrap(),
                    serde_json::to_value(&ui_edit).unwrap()
                );
                let mut doc = Document::new(project.clone());
                doc.execute(cli_edit).unwrap();
                let project = doc.project();
                let strip = strips(project).find(|strip| strip.id() == owner).unwrap();
                let edited = control.value(strip).unwrap();
                let owner = project.control_owner(owner).unwrap();
                let discovered = match owner {
                    ff_core::ControlOwner::Track(track) => project
                        .automation_targets(track)
                        .find(|(name, _)| name == &target),
                    _ => owner.bus_targets().find(|(name, _)| name == &target),
                }
                .unwrap()
                .1;
                assert!((discovered.base - edited).abs() < f64::EPSILON);
            }
        }
    }
}
