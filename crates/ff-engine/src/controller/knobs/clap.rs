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
    name: String,
    min: f64,
    max: f64,
    value: f64,
    text: Option<String>,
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
}

impl Param {
    pub(super) fn label(&self) -> KnobLabel {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the screen needs only pixel precision"
        )]
        let fraction = if self.min < self.max {
            ((self.value - self.min) / (self.max - self.min)).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        KnobLabel {
            name: self.name.chars().take(8).collect(),
            value: self.text.clone().unwrap_or_else(|| self.value.to_string()),
            fraction: Some(fraction),
        }
    }
}
