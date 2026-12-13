use std::time::Instant;

use ff_core::{Command, GestureId, Ticks, Track};
use ff_kontrol::{Button, Event, Leds, Level, screen::Frame};

use super::presets::{Direction, Presets};
use super::{
    Display, TapTempo, UiKey, UiLink, UiRequest, knobs::KnobControls, next_gesture, note_tracks,
    selected_track,
};
use crate::{SessionHandle, session::Snapshot};

#[derive(Clone, Copy)]
enum Action {
    TogglePlay,
    Restart,
    Record,
    Stop,
    ToggleLoop,
    ToggleClick,
    ToggleCountIn,
    Undo,
    Redo,
    TapTempo,
    ToggleTrackView,
    PreviousPage,
    NextPage,
    ToggleMute,
    ToggleSolo,
    ShowPlugin,
    ToggleKnobMode,
    StepPreset(Direction),
}

const PRESET_BUTTONS: [Button; 2] = [Button::PresetUp, Button::PresetDown];

// Button, whether SHIFT is held, action. Unlisted combinations do nothing.
const BUTTONS: &[(Button, bool, Action)] = &[
    (Button::Play, false, Action::TogglePlay),
    (Button::Play, true, Action::Restart),
    (Button::Rec, false, Action::Record),
    (Button::Rec, true, Action::ToggleCountIn),
    (Button::Stop, false, Action::Stop),
    (Button::Loop, false, Action::ToggleLoop),
    (Button::Metro, false, Action::ToggleClick),
    (Button::Undo, false, Action::Undo),
    (Button::Undo, true, Action::Redo),
    (Button::Tempo, false, Action::TapTempo),
    (Button::Tempo, true, Action::TapTempo),
    (Button::Track, false, Action::ToggleTrackView),
    (Button::PageLeft, false, Action::PreviousPage),
    (Button::PageRight, false, Action::NextPage),
    (Button::PageLeft, true, Action::ToggleMute),
    (Button::PageRight, true, Action::ToggleSolo),
    (Button::Plugin, false, Action::ShowPlugin),
    (Button::Plugin, true, Action::ToggleKnobMode),
    (Button::PresetUp, false, Action::StepPreset(Direction::Next)),
    (
        Button::PresetDown,
        false,
        Action::StepPreset(Direction::Previous),
    ),
];

#[derive(Default)]
pub(super) struct Bindings {
    shift: bool,
    tempo_held: bool,
    tempo: TapTempo,
    tempo_gesture: Option<GestureId>,
    knobs_midi: bool,
    knobs: KnobControls,
    presets: Presets,
    ui: UiLink,
}

impl Bindings {
    pub(super) fn new(ui: UiLink) -> Self {
        Self {
            ui,
            ..Self::default()
        }
    }

    pub(super) fn poll_clap(&mut self) {
        self.knobs.poll_clap();
    }

    pub(super) fn reset_connection(&mut self) {
        // Page selection belongs to the live session, not the USB connection.
        let mut knobs = std::mem::take(&mut self.knobs);
        knobs.reset_input();
        *self = Self {
            knobs,
            presets: std::mem::take(&mut self.presets),
            ..Self::new(self.ui.clone())
        };
    }

    pub(super) fn knob_frame(
        &mut self,
        session: &SessionHandle,
        view: &Snapshot,
        now: Instant,
    ) -> Frame {
        self.knobs.frame(session, view, now)
    }

    pub(super) fn show_knob_message(&mut self, display: &mut Display) {
        if let Some(lines) = self.knobs.take_message() {
            display.show_message(&lines.iter().map(String::as_str).collect::<Vec<_>>());
        }
    }

    pub(super) fn knobs_midi(&self) -> bool {
        self.knobs_midi
    }

    pub(super) fn leds(&self, view: &Snapshot, track_view: bool) -> Leds {
        let status = &view.status;
        let track = selected_track(view);
        let mut leds = Leds::default();
        for &(button, _, _) in BUTTONS {
            leds.set(button, Level::Dim);
        }
        leds.set(Button::Shift, Level::Dim);
        for (button, on) in [
            (Button::Play, status.transport.playing),
            (
                Button::Rec,
                status.recording && (!view.counting_in() || view.playhead.count_in_pulse()),
            ),
            (Button::Loop, status.transport.loop_region.on),
            (Button::Metro, status.click),
            (Button::Shift, self.shift),
            (Button::Tempo, self.tempo_held),
            (Button::Track, track_view),
            (Button::PageLeft, track.is_some_and(Track::muted)),
            (Button::PageRight, track.is_some_and(Track::soloed)),
            (Button::Plugin, self.knobs_midi),
        ] {
            if on {
                leds.set(button, Level::Bright);
            }
        }
        if status.undo_depth == 0 {
            leds.set(Button::Undo, Level::Off);
        }
        if !track.is_some_and(|track| match track.clap_id() {
            Some(plugin) => matches!(
                crate::preset_folders::index(plugin, true).0,
                Ok(ff_clap::PresetStatus::Complete(index)) if !index.presets.is_empty()
            ),
            None => view.project.track_sound(track).is_some(),
        }) {
            for button in PRESET_BUTTONS {
                leds.set(button, Level::Off);
            }
        }
        leds
    }

    fn action(&self, button: Button) -> Option<Action> {
        BUTTONS.iter().find_map(|&(key, shifted, action)| {
            (key == button && shifted == self.shift).then_some(action)
        })
    }

    pub(super) fn waits_for_clap(&self, event: Event) -> bool {
        self.knobs.clap_busy()
            && match event {
                Event::Encoder { .. } | Event::Pressed(Button::Up | Button::Down) => true,
                // A detent must use the knob page reloaded from the preset, not the cached one.
                Event::Turned { .. } => !self.knobs_midi && self.knobs.preset_pending(),
                Event::Pressed(button) => !matches!(
                    self.action(button),
                    None | Some(
                        Action::PreviousPage
                            | Action::NextPage
                            | Action::ToggleTrackView
                            | Action::ToggleKnobMode
                            | Action::StepPreset(_)
                    )
                ),
                _ => false,
            }
    }

    pub(super) fn handle(
        &mut self,
        event: Event,
        now: Instant,
        session: &SessionHandle,
        display: &mut Display,
    ) {
        if self.knobs_midi && matches!(event, Event::Turned { .. } | Event::Touched { .. }) {
            return;
        }
        display.track_activity(now);
        match event {
            Event::Pressed(Button::Shift) => self.shift = true,
            Event::Released(Button::Shift) => self.shift = false,
            Event::Pressed(Button::Up) => self.push(UiKey::Up, session),
            Event::Pressed(Button::Down) => self.push(UiKey::Down, session),
            Event::Pressed(Button::Left) => self.push(UiKey::Left, session),
            Event::Pressed(Button::Right) => self.push(UiKey::Right, session),
            Event::Pressed(Button::Press) => self.push(UiKey::Enter, session),
            Event::Pressed(button @ (Button::Browser | Button::Quantize)) if !self.shift => {
                let track = session.status().armed;
                let request = if button == Button::Browser {
                    UiRequest::Browser { track }
                } else {
                    UiRequest::Quantize { track }
                };
                if !self.ui.send(request) {
                    display.show_message(&["Open the window"]);
                }
            }
            Event::Encoder { steps } => self.move_track(session, steps),
            Event::Touched { knob, on } => {
                if on {
                    display.clear_overlays();
                }
                self.knobs.touch(session, usize::from(knob), on, now);
            }
            Event::Turned { knob, steps } => {
                display.clear_overlays();
                self.knobs.turn(session, usize::from(knob), steps, now);
            }
            Event::Pressed(button) => {
                if let Some(action) = self.action(button) {
                    self.execute(action, now, session, display);
                }
            }
            Event::Released(Button::Tempo) => self.tempo_held = false,
            Event::Released(_) => (),
        }
    }

    fn push(&mut self, key: UiKey, session: &SessionHandle) {
        if !self.ui.send(UiRequest::Key(key)) {
            match key {
                UiKey::Up => self.move_track(session, -1),
                UiKey::Down => self.move_track(session, 1),
                UiKey::Left | UiKey::Right | UiKey::Enter => {}
            }
        }
    }

    fn move_track(&mut self, session: &SessionHandle, steps: i32) {
        move_track(session, steps);
        self.knobs.sync(session, &session.view());
    }

    fn execute(
        &mut self,
        action: Action,
        now: Instant,
        session: &SessionHandle,
        display: &mut Display,
    ) {
        let command = match action {
            Action::TogglePlay if session.status().transport.playing => Command::Stop,
            Action::TogglePlay => Command::Resume,
            Action::Restart => {
                let project = session.snapshot();
                let region = project.loop_region();
                let beat = if region.enabled() {
                    region.start()
                } else {
                    Ticks::ZERO
                };
                if session
                    .execute(Command::Seek { beat }.into())
                    .result
                    .is_err()
                {
                    return;
                }
                Command::Resume
            }
            Action::Record => Command::Record,
            Action::Stop => Command::Stop,
            Action::ToggleLoop if session.status().transport.loop_region.on => Command::LoopOff,
            Action::ToggleLoop => Command::LoopOn,
            Action::ToggleClick if session.status().click => Command::ClickOff,
            Action::ToggleClick => Command::ClickOn,
            Action::ToggleCountIn => {
                toggle_count_in(session, display);
                return;
            }
            Action::Undo => Command::Undo,
            Action::Redo => Command::Redo,
            Action::TapTempo => {
                self.tempo_held = true;
                self.tap(now, session, display);
                return;
            }
            Action::ToggleTrackView => {
                display.toggle_track_view(now);
                return;
            }
            Action::PreviousPage | Action::NextPage => {
                if !self.knobs_midi {
                    let steps = if matches!(action, Action::PreviousPage) {
                        -1
                    } else {
                        1
                    };
                    self.knobs.page_by(session, steps);
                    display.clear_overlays();
                }
                return;
            }
            Action::ToggleMute | Action::ToggleSolo => {
                let view = session.view();
                let Some(track) = selected_track(&view) else {
                    return;
                };
                if matches!(action, Action::ToggleMute) {
                    Command::TrackMute {
                        track: track.id().into(),
                        on: Some(!track.muted()),
                    }
                } else {
                    Command::TrackSolo {
                        track: track.id().into(),
                        on: Some(!track.soloed()),
                    }
                }
            }
            Action::ShowPlugin => {
                show_plugin(session, display, &self.ui);
                return;
            }
            Action::StepPreset(direction) => {
                display.clear_overlays();
                self.knobs.reset_input();
                self.presets
                    .step(session, &mut self.knobs, direction, display);
                return;
            }
            Action::ToggleKnobMode => {
                self.knobs_midi = !self.knobs_midi;
                self.knobs.reset_input();
                display.clear_overlays();
                return;
            }
        };
        if let Err(error) = session.execute(command.into()).result {
            let message = match error.code.as_str() {
                "no_record_track" => "Arm a note track",
                "nothing_to_undo" => "Nothing to undo",
                "nothing_to_redo" => "Nothing to redo",
                _ => return,
            };
            display.show_message(&[message]);
        }
    }

    fn tap(&mut self, now: Instant, session: &SessionHandle, display: &mut Display) {
        let Some(bpm) = self.tempo.tap(now) else {
            self.tempo_gesture = None;
            return;
        };
        let gesture = *self.tempo_gesture.get_or_insert_with(next_gesture);
        if session
            .execute_gesture(Command::TempoSet { bpm }.into(), gesture)
            .result
            .is_ok()
        {
            display.show_message(&["Tempo", &format!("{bpm:.1} BPM")]);
        }
    }
}

fn toggle_count_in(session: &SessionHandle, display: &mut Display) {
    let (command, message) = if session.status().count_in {
        (Command::CountInOff, "Count-in off")
    } else {
        (Command::CountInOn, "Count-in on")
    };
    if session.execute(command.into()).result.is_ok() {
        display.show_message(&[message]);
    }
}

fn show_plugin(session: &SessionHandle, display: &mut Display, ui: &UiLink) {
    let view = session.view();
    let Some(track) = selected_track(&view) else {
        return;
    };
    if track.clap_id().is_none() {
        if !ui.send(UiRequest::PatchPanel {
            track: track.id().into(),
        }) {
            display.show_message(&["No plugin editor"]);
        }
    } else if let Err(error) = session
        .execute(
            Command::PluginShow {
                target: track.id().into(),
            }
            .into(),
        )
        .result
    {
        display.show_message(&[&error.message]);
    }
}

fn move_track(session: &SessionHandle, steps: i32) {
    for _ in 0..steps.unsigned_abs() {
        let view = session.view();
        let mut tracks = note_tracks(&view.project);
        let next = match view.status.armed.as_deref() {
            None => tracks.next(),
            Some(id) if steps > 0 => tracks.skip_while(|track| track.id() != id).nth(1),
            Some(id) => tracks.rev().skip_while(|track| track.id() != id).nth(1),
        };
        let Some(next) = next else { break };
        let command = Command::TrackArm {
            track: next.id().into(),
        };
        if session.execute(command.into()).result.is_err() {
            break;
        }
    }
}
