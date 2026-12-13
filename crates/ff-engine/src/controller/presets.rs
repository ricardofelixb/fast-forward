use std::collections::BTreeMap;

use ff_core::{CatalogFilter, ClapSound, Command, Track, TrackKey};

use super::{
    Display,
    clap_worker::{Change, Edit},
    knobs::KnobControls,
    next_gesture, selected_track,
};
use crate::{SessionHandle, session::Snapshot};

#[derive(Clone, Copy)]
pub(super) enum Direction {
    Next,
    Previous,
}

impl Direction {
    fn step(self, current: Option<usize>, len: usize) -> usize {
        match self {
            Self::Next => current.map_or(0, |index| (index + 1) % len),
            Self::Previous => current
                .filter(|&index| index > 0)
                .map_or(len - 1, |index| index - 1),
        }
    }
}

/// The song stores no CLAP preset name, so the keyboard remembers its last target per track.
#[derive(Default)]
pub(super) struct Presets {
    generation: u64,
    targets: BTreeMap<TrackKey, String>,
}

impl Presets {
    pub(super) fn step(
        &mut self,
        session: &SessionHandle,
        knobs: &mut KnobControls,
        direction: Direction,
        display: &mut Display,
    ) {
        let view = session.view();
        if self.generation != view.load_generation {
            self.generation = view.load_generation;
            self.targets.clear();
        }
        let Some(track) = selected_track(&view) else {
            return;
        };
        match track.clap_sound() {
            Some(sound) => self.step_clap(session, knobs, track, sound, direction, display),
            None => step_sound(session, &view, track, direction, display),
        }
    }

    fn step_clap(
        &mut self,
        session: &SessionHandle,
        knobs: &mut KnobControls,
        track: &Track,
        sound: &ClapSound,
        direction: Direction,
        display: &mut Display,
    ) {
        let list = Command::PluginPresetList {
            target: track.id().into(),
            find: None,
            no_wait: true,
        };
        let list = match session.execute(list.into()).result {
            Ok(list) => list,
            Err(error) => return display.show_message(&[&error.code]),
        };
        let refs: Vec<_> = list["presets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|preset| preset["ref"].as_str())
            .collect();
        if list["supported"] == false {
            return display.show_message(&["No presets"]);
        }
        if list["complete"] != true {
            return display.show_message(&["Indexing presets…"]);
        }
        if refs.is_empty() {
            return display.show_message(&["No presets"]);
        }
        let current = self
            .targets
            .get(&track.key())
            .and_then(|target| refs.iter().position(|reference| reference == target));
        let target = refs[direction.step(current, refs.len())].to_owned();
        self.targets.insert(track.key(), target.clone());
        knobs.queue_clap(
            session,
            Edit {
                track: track.key(),
                sound: sound.clone(),
                change: Change::Preset(target),
                gesture: next_gesture(),
            },
        );
    }
}

fn step_sound(
    session: &SessionHandle,
    view: &Snapshot,
    track: &Track,
    direction: Direction,
    display: &mut Display,
) {
    let Some(sound) = view.project.track_sound(track) else {
        return;
    };
    let entries: Vec<_> = view
        .project
        .filter_catalog(CatalogFilter {
            kind: Some(sound.kind()),
            ..CatalogFilter::default()
        })
        .collect();
    let Some(current) = entries.iter().position(|entry| entry.id == sound.id) else {
        return;
    };
    let next = entries[direction.step(Some(current), entries.len())];
    if let Err(error) = session
        .execute_in_generation(
            Command::TrackPatch {
                track: track.id().into(),
                patch: next.id.reference().into_owned(),
            }
            .into(),
            view.load_generation,
        )
        .result
    {
        display.show_message(&[&error.code]);
    }
}
