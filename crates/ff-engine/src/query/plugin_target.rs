use ff_clap::{BLOCK_FRAMES, ClapError};
use ff_core::{ClapSound, Project, Track};
use serde_json::{Value, json};

use crate::RequestError;

pub(super) fn offline_info(project: &Project, id: &str) -> Result<Value, RequestError> {
    Target::resolve(project, id)?.info(id, ff_dsp::SAMPLE_RATE, |_| Ok(None))
}

pub(crate) enum Target<'a> {
    Track(&'a Track),
    Effect(&'a ClapSound),
}

impl<'a> Target<'a> {
    pub(crate) fn resolve(project: &'a Project, id: &str) -> Result<Self, RequestError> {
        if let Ok(track) = project.track(id) {
            return Ok(Self::Track(track));
        }
        if let Some(sound) = project.clap_target(id) {
            return Ok(Self::Effect(sound));
        }
        if project
            .tracks()
            .iter()
            .any(|track| track.inserts().iter().any(|insert| insert.id() == id))
            || project
                .returns()
                .iter()
                .any(|ret| ret.effects().iter().any(|effect| effect.id() == id))
        {
            return Err(RequestError::new(
                "not_clap_effect",
                format!("{id}: this effect is not a CLAP plugin."),
                "Use a CLAP effect ID from track insert list or mixer.",
            ));
        }
        Err(RequestError::new(
            "unknown_plugin_target",
            format!("{id}: no track or effect has this ID."),
            "Use a track ID from track list or a CLAP effect ID from mixer.",
        ))
    }

    pub(crate) fn info(
        &self,
        id: &str,
        rate: u32,
        live_latency: impl FnOnce(&ClapSound) -> Result<Option<u32>, RequestError>,
    ) -> Result<Value, RequestError> {
        let sound = self.sound().ok_or_else(|| {
            RequestError::new(
                "not_plugin_track",
                format!("{id}: track has no CLAP instrument."),
                "Use a note track with a CLAP instrument assigned.",
            )
        })?;
        let plugin = sound.clap_id();
        let unavailable = |error| self.unavailable(id, plugin, error);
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
            Self::Effect(_) => u32::try_from(BLOCK_FRAMES).expect("CLAP slot size fits in u32"),
        }
    }

    fn offline_latency(&self, sound: &ClapSound, rate: u32) -> Result<u32, ClapError> {
        let plugin = sound.clap_id();
        let state = sound.state().cloned();
        match self {
            Self::Track(_) => ff_clap::prepare_instrument_with_state(plugin, state, rate)?
                .state_handle()
                .latency(),
            Self::Effect(_) => Ok(ff_clap::prepare_effect(plugin, rate, state)?.latency()),
        }
    }

    fn unavailable(&self, id: &str, plugin: &str, error: ClapError) -> RequestError {
        match self {
            Self::Track(_) => ff_dsp::clap_unavailable(id, plugin, error).into(),
            Self::Effect(_) => RequestError::new(
                "clap_unavailable",
                format!("{id}: CLAP effect {plugin:?}: {error}"),
                "Check that a compatible stereo effect with this descriptor ID is installed.",
            ),
        }
    }

    pub(crate) fn sound(&self) -> Option<&'a ClapSound> {
        match self {
            Self::Track(track) => track.clap_sound(),
            Self::Effect(sound) => Some(sound),
        }
    }
}
