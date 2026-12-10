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
                target: track.into(),
                find: None,
                automatable: true,
            }
            .into(),
        );
        let (params, error) = match reply
            .result
            .map_err(|error| error.code)
            .and_then(|mut list| {
                serde_json::from_value::<Vec<Param>>(list["params"].take())
                    .map_err(|_invalid_row| "Invalid parameter list".into())
            }) {
            Ok(params) => (params, None),
            Err(code) => (Vec::new(), Some(code)),
        };
        let empty = params.is_empty()
            && error
                .as_deref()
                .is_none_or(|code| code == "plugin_no_params");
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
        let text = if target.is_none() {
            self.text.clone().unwrap_or_else(|| value.to_string())
        } else if self.stepped() || value.to_bits() == 0 {
            value.to_string()
        } else if (1e-4..1e6).contains(&value.abs()) {
            let rounded = format!("{value:.5}");
            rounded.trim_end_matches('0').trim_end_matches('.').into()
        } else {
            format!("{value:.2e}")
        };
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
            value: text,
            fraction: Some(fraction),
        }
    }
}
