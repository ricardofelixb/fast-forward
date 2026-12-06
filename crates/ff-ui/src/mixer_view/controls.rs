use ff_core::{Command, Project, TrackKind};

use super::{Mixer, Strip, send_level, strips};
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
                if let Strip::Track(track) = strip
                    && track.kind() == TrackKind::Notes
                {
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
            MixerKey::RemoveStrip => match strip {
                Strip::Track(track) => Some(Command::TrackRemove {
                    track: track.id().to_owned(),
                }),
                Strip::Return(ret) => Some(Command::ReturnRemove {
                    ret: ret.id().to_owned(),
                }),
                Strip::Master(_) => None,
            },
            MixerKey::Solo | MixerKey::Limiter => None,
        }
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
            // Step in tenths so starting on a tenth reaches the end stops exactly.
            let pan = step.map_or(0.0, |delta| (current * 10.0 + delta) / 10.0);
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
            if let Some(delta) = step {
                let db = match send_level(track, ret) {
                    Some(level) => level + delta,
                    None if delta > 0.0 => -12.0,
                    None => return None,
                };
                Command::SendSet {
                    track: id(),
                    ret: ret.id().to_owned(),
                    db,
                }
            } else {
                Command::SendRemove {
                    track: id(),
                    ret: ret.id().to_owned(),
                }
            }
        }
    })
}
