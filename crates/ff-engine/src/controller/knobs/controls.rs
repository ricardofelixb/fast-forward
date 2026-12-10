use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use ff_core::{CatalogPayload, Command, GestureId, Patch, Project, factory_copy};
use ff_kontrol::screen::{self, Frame};

use super::{Knob, KnobMap, SLOTS};
use crate::{
    Request, SessionHandle,
    controller::{next_gesture, selected_track},
    session::Snapshot,
};

const GESTURE_IDLE: Duration = Duration::from_millis(1_500);
const DETAIL_LINGER: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(in crate::controller) struct KnobControls {
    generation: u64,
    track: Option<String>,
    pages: BTreeMap<String, usize>,
    touched: [bool; SLOTS],
    gesture: Option<Gesture>,
    detail: Option<Detail>,
}

struct Gesture {
    id: GestureId,
    slot: usize,
    last_turn: Instant,
}

struct Detail {
    slot: usize,
    parameter: String,
    until: Option<Instant>,
}

impl KnobControls {
    pub(in crate::controller) fn sync(&mut self, view: &Snapshot) {
        if self.generation != view.load_generation {
            self.generation = view.load_generation;
            self.pages.clear();
            self.clear_focus();
        }
        let track = selected_track(view).map(ff_core::Track::id);
        if self.track.as_deref() != track {
            self.track = track.map(str::to_owned);
            self.clear_focus();
        }
    }

    pub(in crate::controller) fn reset_input(&mut self) {
        self.touched.fill(false);
        self.clear_focus();
    }

    fn clear_focus(&mut self) {
        self.gesture = None;
        self.detail = None;
    }

    fn page_index(&self, map: &KnobMap) -> usize {
        self.track
            .as_ref()
            .and_then(|track| self.pages.get(track))
            .copied()
            .unwrap_or_default()
            .min(map.pages() - 1)
    }

    pub(in crate::controller) fn page_by(&mut self, view: &Snapshot, steps: isize) {
        self.sync(view);
        let (Some(track), Some(patch)) = (&self.track, selected_patch(view)) else {
            return;
        };
        let map = KnobMap::new(patch);
        let page = self.page_index(&map);
        let next = page.saturating_add_signed(steps).min(map.pages() - 1);
        if next != page {
            self.pages.insert(track.clone(), next);
            self.clear_focus();
        }
    }

    pub(in crate::controller) fn touch(
        &mut self,
        view: &Snapshot,
        slot: usize,
        on: bool,
        now: Instant,
    ) {
        self.sync(view);
        self.touched[slot] = on;
        if self.gesture.as_ref().is_some_and(|gesture| {
            if on {
                gesture.slot != slot
            } else {
                gesture.slot == slot
            }
        }) {
            self.gesture = None;
        }
        if on {
            self.detail = selected_patch(view).and_then(|patch| {
                let map = KnobMap::new(patch);
                let knob = map.page(self.page_index(&map)).get(slot)?;
                Some(Detail {
                    slot,
                    parameter: knob.parameter().into(),
                    until: None,
                })
            });
        } else if let Some(detail) = &mut self.detail
            && detail.slot == slot
        {
            detail.until = Some(now + DETAIL_LINGER);
        }
    }

    pub(in crate::controller) fn turn(
        &mut self,
        session: &SessionHandle,
        slot: usize,
        steps: i32,
        now: Instant,
    ) {
        let view = session.view();
        self.sync(&view);
        if self.gesture.as_ref().is_some_and(|gesture| {
            gesture.slot != slot || now.duration_since(gesture.last_turn) >= GESTURE_IDLE
        }) {
            self.gesture = None;
        }
        let (Some(track), Some(patch)) = (&self.track, selected_patch(&view)) else {
            return;
        };
        let map = KnobMap::new(patch);
        let Some(knob) = map.page(self.page_index(&map)).get(slot) else {
            return;
        };
        self.detail = Some(Detail {
            slot,
            parameter: knob.parameter().into(),
            until: (!self.touched[slot]).then_some(now + DETAIL_LINGER),
        });
        let gesture = self.gesture.get_or_insert_with(|| Gesture {
            id: next_gesture(),
            slot,
            last_turn: now,
        });
        gesture.last_turn = now;
        if let Some(request) = edit_request(&view.project, track, patch, knob, steps)
            && session.execute_gesture(request, gesture.id).result.is_err()
        {
            self.gesture = None;
        }
    }

    pub(in crate::controller) fn frame(&mut self, view: &Snapshot, now: Instant) -> Frame {
        self.sync(view);
        let track = selected_track(view);
        let title = track.map_or("", ff_core::Track::name);
        let message = match track
            .and_then(|track| view.project.track_sound(track))
            .map(|sound| sound.payload)
        {
            Some(CatalogPayload::Patch(patch)) => {
                // Read a fresh snapshot each time: revisions from any client can change the map or values.
                let map = KnobMap::new(patch);
                let page = self.page_index(&map);
                let knobs = map.page(page);
                if let Some(detail) = &self.detail
                    && detail.until.is_none_or(|until| now < until)
                    && let Some(knob) = knobs.get(detail.slot)
                    && knob.parameter() == detail.parameter
                {
                    let label = knob.label();
                    return screen::detail(&label.name, &label.value, label.fraction);
                }
                let labels = std::array::from_fn(|i| knobs.get(i).map(Knob::label));
                return screen::page(
                    &format!("{title}  {}", patch.name()),
                    page + 1,
                    map.pages(),
                    &labels,
                );
            }
            Some(CatalogPayload::Kit(_)) => "Kit: no knobs",
            _ => "No sound",
        };
        let mut frame = screen::page(title, 1, 1, &std::array::from_fn(|_| None));
        frame.text(0, 7, message, 1);
        frame
    }
}

fn selected_patch(view: &Snapshot) -> Option<&Patch> {
    match view.project.track_sound(selected_track(view)?)?.payload {
        CatalogPayload::Patch(patch) => Some(patch),
        _ => None,
    }
}

fn edit_request(
    project: &Project,
    track: &str,
    patch: &Patch,
    knob: &Knob,
    steps: i32,
) -> Option<Request> {
    let value = knob.stepped(steps).filter(|value| *value != knob.value)?;
    let set = |patch| Command::BlockSet {
        patch,
        parameter: knob.parameter().into(),
        value,
    };
    let Some((name, mut commands)) = factory_copy(project, track) else {
        return Some(set(patch.name().into()).into());
    };
    commands.push(set(name));
    Some(Request::Batch((1..).zip(commands).collect()))
}
