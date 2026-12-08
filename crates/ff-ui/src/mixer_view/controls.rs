use ff_core::{Command, LIMITER_GAIN, PAN, Project, Return, TrackKind, VOLUME};

use super::{Mixer, Strip, strips};
use crate::keys::MixerKey;

impl Mixer {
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
                strip.arm()
            }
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
    pub(super) fn arm(self) -> Option<Command> {
        if let Self::Track(track) = self
            && track.kind() == TrackKind::Notes
        {
            return Some(Command::TrackArm {
                track: track.id().to_owned(),
            });
        }
        None
    }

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
pub(super) enum Control<'a> {
    Volume,
    Pan,
    Drive,
    Send(&'a Return),
}

impl Control<'_> {
    pub(super) fn value(self, strip: Strip<'_>) -> Option<f64> {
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

    pub(super) fn command(self, strip: Strip<'_>, value: Option<f64>) -> Option<Command> {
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
