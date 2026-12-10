use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use ff_core::{CatalogPayload, Command, GestureId, Patch, Project, factory_copy};
use ff_kontrol::screen::{self, Frame};

use super::{
    Knob, KnobMap, SLOTS,
    clap::{ClapPage, Param},
};
use crate::{
    Request, SessionHandle,
    controller::{
        clap_worker::{Change, ClapWorker, Edit},
        next_gesture, selected_track,
    },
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
    clap: Option<ClapPage>,
    worker: Option<ClapWorker>,
    message: Option<Vec<String>>,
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
    pub(in crate::controller) fn clap_busy(&self) -> bool {
        self.worker.as_ref().is_some_and(ClapWorker::busy)
    }

    pub(in crate::controller) fn preset_pending(&self) -> bool {
        self.worker.as_ref().is_some_and(ClapWorker::preset_pending)
    }

    pub(in crate::controller) fn poll_clap(&mut self) {
        let Some((edit, reply, sound)) = self.worker.as_mut().and_then(ClapWorker::poll) else {
            return;
        };
        let page = match (&self.track, &mut self.clap) {
            (Some(track), Some(page)) if edit.targets(track, &page.sound) => Some(page),
            _ => None,
        };
        let preset = matches!(edit.change, Change::Preset(_));
        match reply.result {
            Ok(result) if preset => {
                let field = |name| {
                    result["preset"][name]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned()
                };
                self.message = Some(vec![field("name"), field("category")]);
            }
            Ok(mut result) => {
                if let (Some(page), Some(sound)) = (page, sound)
                    && let Ok(param) = serde_json::from_value(result["param"].take())
                {
                    page.update(sound, param);
                }
            }
            Err(error) if preset || page.is_some() => self.message = Some(vec![error.code]),
            Err(_) => (),
        }
    }

    pub(in crate::controller) fn queue_clap(&mut self, session: &SessionHandle, edit: Edit) {
        if self.worker.is_none() {
            self.worker = ClapWorker::start(session.clone()).ok();
        }
        if !self
            .worker
            .as_mut()
            .is_some_and(|worker| worker.queue(edit))
        {
            self.message = Some(vec!["Controller worker unavailable".into()]);
        }
    }

    pub(in crate::controller) fn sync(&mut self, session: &SessionHandle, view: &Snapshot) {
        let reloaded = self.generation != view.load_generation;
        if reloaded {
            self.generation = view.load_generation;
            self.pages.clear();
        }
        let track = selected_track(view);
        let id = track.map(ff_core::Track::id);
        let sound = track.and_then(ff_core::Track::clap_sound);
        if reloaded
            || self.track.as_deref() != id
            || self
                .clap
                .as_ref()
                .is_some_and(|page| sound.is_none_or(|sound| !page.sound.same_assignment(sound)))
        {
            self.track = id.map(str::to_owned);
            self.clap = None;
            self.message = None;
            self.clear_focus();
        }
        // The session owner may be waiting for a set. Use the cached page until it replies.
        if let (Some(id), Some(sound)) = (id, sound)
            && !self.clap_busy()
            && self
                .clap
                .as_ref()
                .is_none_or(|page| !page.sound.same_revision(sound))
        {
            let (page, error) = ClapPage::load(session, id, sound);
            self.clap = Some(page);
            if let Some(error) = error {
                self.message = Some(vec![error]);
            }
            self.gesture = None;
        }
    }

    pub(in crate::controller) fn take_message(&mut self) -> Option<Vec<String>> {
        self.message.take()
    }

    pub(in crate::controller) fn reset_input(&mut self) {
        self.touched.fill(false);
        self.clear_focus();
    }

    fn clear_focus(&mut self) {
        self.gesture = None;
        self.detail = None;
    }

    fn page_index(&self, pages: usize) -> usize {
        self.track
            .as_ref()
            .and_then(|track| self.pages.get(track))
            .copied()
            .unwrap_or_default()
            .min(pages - 1)
    }

    pub(in crate::controller) fn page_by(&mut self, session: &SessionHandle, steps: isize) {
        let view = session.view();
        self.sync(session, &view);
        let Some(track) = &self.track else { return };
        let pages = self.clap.as_ref().map_or_else(
            || selected_patch(&view).map_or(1, |patch| KnobMap::new(patch).pages()),
            ClapPage::pages,
        );
        let page = self.page_index(pages);
        let next = page.saturating_add_signed(steps).min(pages - 1);
        if next != page {
            self.pages.insert(track.clone(), next);
            self.clear_focus();
        }
    }

    pub(in crate::controller) fn touch(
        &mut self,
        session: &SessionHandle,
        slot: usize,
        on: bool,
        now: Instant,
    ) {
        let view = session.view();
        self.sync(session, &view);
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
            self.detail = self.parameter(&view, slot).map(|parameter| Detail {
                slot,
                parameter,
                until: None,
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
        self.sync(session, &view);
        if self.gesture.as_ref().is_some_and(|gesture| {
            gesture.slot != slot || now.duration_since(gesture.last_turn) >= GESTURE_IDLE
        }) {
            self.gesture = None;
        }
        let Some(track) = self.track.clone() else {
            return;
        };
        if let Some(page) = &self.clap {
            let Some(param) = page.page(self.page_index(page.pages())).get(slot) else {
                return;
            };
            let id = param.id;
            let sound = page.sound.clone();
            let current = self.target(&track, page, param).unwrap_or(param.value);
            let value = param.turn(current, steps);
            let gesture = self.focus(slot, id.to_string(), now);
            if value.to_bits() == current.to_bits() {
                return;
            }
            let edit = Edit {
                track,
                sound,
                change: Change::Param { id, value },
                gesture,
            };
            self.queue_clap(session, edit);
        } else if let Some(patch) = selected_patch(&view) {
            let map = KnobMap::new(patch);
            let Some(knob) = map.page(self.page_index(map.pages())).get(slot) else {
                return;
            };
            let gesture = self.focus(slot, knob.parameter().into(), now);
            if let Some(request) = edit_request(&view.project, &track, patch, knob, steps)
                && session.execute_gesture(request, gesture).result.is_err()
            {
                self.gesture = None;
            }
        }
    }

    fn parameter(&self, view: &Snapshot, slot: usize) -> Option<String> {
        if let Some(clap) = &self.clap {
            let param = clap.page(self.page_index(clap.pages())).get(slot)?;
            return Some(param.id.to_string());
        }
        let map = KnobMap::new(selected_patch(view)?);
        let knob = map.page(self.page_index(map.pages())).get(slot)?;
        Some(knob.parameter().into())
    }

    fn focus(&mut self, slot: usize, parameter: String, now: Instant) -> GestureId {
        self.detail = Some(Detail {
            slot,
            parameter,
            until: (!self.touched[slot]).then_some(now + DETAIL_LINGER),
        });
        let gesture = self.gesture.get_or_insert_with(|| Gesture {
            id: next_gesture(),
            slot,
            last_turn: now,
        });
        gesture.last_turn = now;
        gesture.id
    }

    fn target(&self, track: &str, page: &ClapPage, param: &Param) -> Option<f64> {
        self.worker.as_ref()?.target(track, &page.sound, param.id)
    }

    pub(in crate::controller) fn frame(
        &mut self,
        session: &SessionHandle,
        view: &Snapshot,
        now: Instant,
    ) -> Frame {
        self.sync(session, view);
        // A plugin that failed to list keeps the plain track page under its error message.
        if let (Some(track), Some(clap)) = (&self.track, &self.clap)
            && (clap.empty || !clap.page(0).is_empty())
        {
            if clap.empty {
                return screen::message(&["No parameters"]);
            }
            let page = self.page_index(clap.pages());
            let knobs = clap.page(page);
            let label = |param: &Param| param.label(self.target(track, clap, param));
            if let Some(detail) = &self.detail
                && detail.until.is_none_or(|until| now < until)
                && let Some(param) = knobs.get(detail.slot)
                && param.id.to_string() == detail.parameter
            {
                let label = label(param);
                return screen::detail(&label.name, &label.value, label.fraction);
            }
            let labels = std::array::from_fn(|i| knobs.get(i).map(label));
            return screen::page(&clap.title, page + 1, clap.pages(), &labels);
        }
        let track = selected_track(view);
        let title = track.map_or("", ff_core::Track::name);
        if self.clap.is_none() && track.is_some_and(|track| track.clap_id().is_some()) {
            return screen::message(&["Loading parameters"]);
        }
        let message = match track
            .and_then(|track| view.project.track_sound(track))
            .map(|sound| sound.payload)
        {
            Some(CatalogPayload::Patch(patch)) => {
                // Read a fresh snapshot each time: revisions from any client can change the map or values.
                let map = KnobMap::new(patch);
                let page = self.page_index(map.pages());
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
