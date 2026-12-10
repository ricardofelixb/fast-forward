use ff_core::{CatalogFilter, Command};

use super::{Display, selected_track};
use crate::SessionHandle;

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

pub(super) fn step(session: &SessionHandle, direction: Direction, display: &mut Display) {
    let view = session.view();
    let Some(track) = selected_track(&view) else {
        return;
    };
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
