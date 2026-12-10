use std::time::Instant;

use ff_core::{Command, GestureId, Ticks};
use ff_kontrol::{Button, Event, Leds, Level};

use super::{Display, TapTempo, next_gesture};
use crate::SessionHandle;

#[derive(Clone, Copy)]
enum Action {
    TogglePlay,
    Restart,
    Record,
    Stop,
    ToggleLoop,
    ToggleClick,
    Undo,
    Redo,
    TapTempo,
}

// Button, whether SHIFT is held, action. Unlisted combinations do nothing.
const BUTTONS: &[(Button, bool, Action)] = &[
    (Button::Play, false, Action::TogglePlay),
    (Button::Play, true, Action::Restart),
    (Button::Rec, false, Action::Record),
    (Button::Stop, false, Action::Stop),
    (Button::Loop, false, Action::ToggleLoop),
    (Button::Metro, false, Action::ToggleClick),
    (Button::Undo, false, Action::Undo),
    (Button::Undo, true, Action::Redo),
    (Button::Tempo, false, Action::TapTempo),
    (Button::Tempo, true, Action::TapTempo),
];

pub(super) struct Bindings {
    shift: bool,
    leds: Leds,
    tempo: TapTempo,
    tempo_gesture: Option<GestureId>,
}

impl Default for Bindings {
    fn default() -> Self {
        let mut leds = Leds::default();
        leds.set(Button::Tempo, Level::Dim);
        Self {
            shift: false,
            leds,
            tempo: TapTempo::default(),
            tempo_gesture: None,
        }
    }
}

impl Bindings {
    pub(super) fn leds(&self) -> &Leds {
        &self.leds
    }

    /// Returns whether the button LEDs changed.
    pub(super) fn handle(
        &mut self,
        event: Event,
        now: Instant,
        session: &SessionHandle,
        display: &mut Display,
    ) -> bool {
        match event {
            Event::Pressed(Button::Shift) => self.shift = true,
            Event::Released(Button::Shift) => self.shift = false,
            Event::Pressed(button) => {
                if let Some(action) = BUTTONS.iter().find_map(|&(key, shifted, action)| {
                    (key == button && shifted == self.shift).then_some(action)
                }) {
                    return self.execute(action, now, session, display);
                }
            }
            Event::Released(Button::Tempo) => {
                self.leds.set(Button::Tempo, Level::Dim);
                return true;
            }
            _ => (),
        }
        false
    }

    fn execute(
        &mut self,
        action: Action,
        now: Instant,
        session: &SessionHandle,
        display: &mut Display,
    ) -> bool {
        let command = match action {
            Action::TogglePlay if session.status().transport.playing => Command::Stop,
            Action::TogglePlay => Command::Play,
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
                    return false;
                }
                Command::Play
            }
            Action::Record => Command::Record,
            Action::Stop => Command::Stop,
            Action::ToggleLoop if session.status().transport.loop_region.on => Command::LoopOff,
            Action::ToggleLoop => Command::LoopOn,
            Action::ToggleClick if session.status().click => Command::ClickOff,
            Action::ToggleClick => Command::ClickOn,
            Action::Undo => Command::Undo,
            Action::Redo => Command::Redo,
            Action::TapTempo => {
                self.leds.set(Button::Tempo, Level::Bright);
                self.tap(now, session, display);
                return true;
            }
        };
        if let Err(error) = session.execute(command.into()).result {
            let message = match error.code.as_str() {
                "no_record_track" => "Arm a note track",
                "nothing_to_undo" => "Nothing to undo",
                "nothing_to_redo" => "Nothing to redo",
                _ => return false,
            };
            display.show_message(&[message]);
        }
        false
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
