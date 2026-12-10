use ff_core::{ClapSound, Command};
use ff_kontrol::screen::KnobLabel;
use serde::Deserialize;

use super::SLOTS;
use crate::SessionHandle;

pub(super) struct ClapPage {
    pub(super) sound: ClapSound,
    pub(super) title: String,
    params: Vec<Param>,
    pub(super) empty: bool,
}

#[derive(Deserialize)]
pub(super) struct Param {
    pub(super) id: u32,
    name: String,
    min: f64,
    max: f64,
    pub(super) value: f64,
    text: Option<String>,
    flags: Vec<String>,
}

impl ClapPage {
    pub(super) fn load(
        session: &SessionHandle,
        track: &str,
        sound: &ClapSound,
    ) -> (Self, Option<String>) {
        let reply = session.execute(
            Command::PluginParamList {
                track: track.into(),
                find: None,
                automatable: true,
            }
            .into(),
        );
        let (params, empty, error) = match reply.result {
            Ok(mut list) => match serde_json::from_value::<Vec<Param>>(list["params"].take()) {
                Ok(params) => {
                    let empty = params.is_empty();
                    (params, empty, None)
                }
                Err(_) => (Vec::new(), false, Some("Invalid parameter list".into())),
            },
            Err(error) => (
                Vec::new(),
                error.code == "plugin_no_params",
                Some(error.code),
            ),
        };
        let title = ff_clap::installed_instruments()
            .ok()
            .and_then(|plugins| {
                plugins
                    .into_iter()
                    .find(|plugin| plugin.id == sound.clap_id())
            })
            .map_or_else(|| sound.clap_id().into(), |plugin| plugin.name);
        (
            Self {
                sound: sound.clone(),
                title,
                params,
                empty,
            },
            error,
        )
    }

    pub(super) fn pages(&self) -> usize {
        self.params.len().div_ceil(SLOTS).max(1)
    }

    pub(super) fn page(&self, index: usize) -> &[Param] {
        self.params.chunks(SLOTS).nth(index).unwrap_or_default()
    }

    pub(super) fn update(&mut self, sound: ClapSound, param: Param) {
        self.sound = sound;
        if let Some(previous) = self
            .params
            .iter_mut()
            .find(|previous| previous.id == param.id)
        {
            *previous = param;
        }
    }
}

impl Param {
    fn stepped(&self) -> bool {
        self.flags.iter().any(|flag| flag == "stepped")
    }

    pub(super) fn turn(&self, current: f64, steps: i32) -> f64 {
        let step = if self.stepped() {
            1.0
        } else {
            (self.max - self.min) / 100.0
        };
        (current + f64::from(steps) * step).clamp(self.min, self.max)
    }

    pub(super) fn label(&self, target: Option<f64>) -> KnobLabel {
        let value = target.unwrap_or(self.value);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the screen needs only pixel precision"
        )]
        let fraction = if self.min < self.max {
            ((value - self.min) / (self.max - self.min)).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        KnobLabel {
            name: self.name.chars().take(8).collect(),
            value: match target {
                Some(_) if !self.stepped() => {
                    if value.abs() >= 1e6 || (0.0 < value.abs() && value.abs() < 1e-4) {
                        format!("{value:.2e}")
                    } else {
                        format!("{value:.6}")
                            .trim_end_matches('0')
                            .trim_end_matches('.')
                            .into()
                    }
                }
                Some(_) => value.to_string(),
                None => self.text.clone().unwrap_or_else(|| value.to_string()),
            },
            fraction: Some(fraction),
        }
    }
}
