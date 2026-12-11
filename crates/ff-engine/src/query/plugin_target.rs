use ff_clap::{BLOCK_FRAMES, ClapError};
use ff_core::{ClapSound, CommandError, Project, Track};
use serde_json::{Value, json};

use crate::RequestError;

pub(super) fn offline_info(project: &Project, id: &str) -> Result<Value, RequestError> {
    Target::resolve(project, id)?.info(ff_dsp::SAMPLE_RATE, |_| Ok(None))
}

pub(crate) enum Target<'a> {
    Track(&'a Track),
    Effect {
        id: &'a str,
        owner: (&'static str, &'a str),
        sound: &'a ClapSound,
    },
}

impl<'a> Target<'a> {
    pub(crate) fn resolve(project: &'a Project, id: &str) -> Result<Self, CommandError> {
        if let Ok(track) = project.track(id) {
            return Ok(Self::Track(track));
        }
        if let Some((owner, id, sound)) =
            project.clap_targets().find(|(_, target, _)| *target == id)
        {
            let key = if owner == "master" {
                "master"
            } else if project.return_bus(owner).is_ok() {
                "return"
            } else {
                "track"
            };
            return Ok(Self::Effect {
                id,
                owner: (key, owner),
                sound,
            });
        }
        if project
            .tracks()
            .iter()
            .any(|track| track.inserts().iter().any(|insert| insert.id() == id))
            || project
                .returns()
                .iter()
                .any(|ret| ret.effects().iter().any(|effect| effect.id() == id))
            || project
                .master()
                .effects()
                .iter()
                .any(|effect| effect.id() == id)
        {
            return Err(CommandError::new(
                "not_clap_effect",
                format!("{id}: this effect is not a CLAP plugin."),
                "Use a CLAP effect ID from track insert list or mixer.",
            ));
        }
        Err(CommandError::new(
            "unknown_plugin_target",
            format!("{id}: no track or effect has this ID."),
            "Use a track ID from track list or a CLAP effect ID from mixer.",
        ))
    }

    pub(crate) fn info(
        &self,
        rate: u32,
        live_latency: impl FnOnce(&ClapSound) -> Result<Option<u32>, RequestError>,
    ) -> Result<Value, RequestError> {
        let id = self.id();
        let sound = self.require_sound()?;
        let plugin = sound.clap_id();
        let unavailable = |error| self.unavailable(plugin, error);
        let latency_frames = match live_latency(sound)? {
            Some(frames) => frames,
            None => self.offline_latency(sound, rate).map_err(unavailable)?,
        };
        let descriptor = ff_clap::installed_plugins()
            .map_err(|error| unavailable(ClapError::Owner(error)))?
            .into_iter()
            .find(|descriptor| descriptor.id == plugin)
            .ok_or_else(|| unavailable(ClapError::MissingDescriptor(plugin.into())))?;
        let buffer_frames = self.buffer_frames();
        let total_frames = f64::from(latency_frames) + f64::from(buffer_frames);
        let latency_ms = (total_frames * 10_000.0 / f64::from(rate)).round() / 10.0;
        Ok(json!({
            "target": id, "plugin": plugin, "name": descriptor.name, "vendor": descriptor.vendor,
            "kinds": descriptor.kinds(), "latency_frames": latency_frames,
            "buffer_frames": buffer_frames, "latency_ms": latency_ms,
        }))
    }

    fn buffer_frames(&self) -> u32 {
        match self {
            Self::Track(_) => 0,
            Self::Effect { .. } => u32::try_from(BLOCK_FRAMES).expect("CLAP slot size fits in u32"),
        }
    }

    fn offline_latency(&self, sound: &ClapSound, rate: u32) -> Result<u32, ClapError> {
        let plugin = sound.clap_id();
        let state = sound.state().cloned();
        match self {
            Self::Track(_) => ff_clap::prepare_instrument_with_state(plugin, state, rate)?
                .state_handle()
                .latency(),
            Self::Effect { .. } => Ok(ff_clap::prepare_effect(plugin, rate, state)?.latency()),
        }
    }

    pub(crate) fn unavailable(&self, plugin: &str, error: ClapError) -> CommandError {
        let id = self.id();
        match self {
            Self::Track(_) => ff_dsp::clap_unavailable(id, plugin, error),
            Self::Effect { .. } => CommandError::new(
                "clap_unavailable",
                format!("{id}: CLAP effect {plugin:?}: {error}"),
                "Check that a compatible stereo effect with this descriptor ID is installed.",
            ),
        }
    }

    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Track(track) => track.id(),
            Self::Effect { id, .. } => id,
        }
    }

    pub(crate) fn sound(&self) -> Option<&'a ClapSound> {
        match self {
            Self::Track(track) => track.clap_sound(),
            Self::Effect { sound, .. } => Some(sound),
        }
    }

    pub(crate) fn require_sound(&self) -> Result<&'a ClapSound, CommandError> {
        self.sound().ok_or_else(|| {
            CommandError::new(
                "not_plugin_track",
                format!("{}: track has no CLAP instrument.", self.id()),
                "Use a note track with a CLAP instrument assigned.",
            )
        })
    }

    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::Track(_) => "instrument",
            Self::Effect { .. } => "effect",
        }
    }

    pub(crate) fn reply(&self, plugin: &str, mut reply: Value) -> Value {
        let (key, owner) = match self {
            Self::Track(track) => ("track", track.id()),
            Self::Effect { owner, .. } => *owner,
        };
        reply["target"] = json!(self.id());
        reply[key] = json!(owner);
        reply["plugin"] = json!(plugin);
        reply
    }
}
