use ff_core::{ClapSound, Project, Track};

use crate::RequestError;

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

    pub(crate) fn sound(&self) -> Option<&'a ClapSound> {
        match self {
            Self::Track(track) => track.clap_sound(),
            Self::Effect(sound) => Some(sound),
        }
    }
}
