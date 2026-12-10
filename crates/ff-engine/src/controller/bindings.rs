use std::time::Instant;

use ff_core::{Command, GestureId};
use ff_kontrol::{Button, Event, Leds, Level};

use super::{Display, TapTempo, next_gesture};
use crate::SessionHandle;

#[derive(Clone, Copy)]
enum Action {
    TogglePlay,
    TapTempo,
}

const BUTTONS: &[(Button, bool, Action)] = &[
    (Button::Play, false, Action::TogglePlay),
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
                match BUTTONS.iter().find_map(|&(key, shifted, action)| {
                    (key == button && shifted == self.shift).then_some(action)
                }) {
                    Some(Action::TogglePlay) => {
                        let command = if session.status().transport.playing {
                            Command::Stop
                        } else {
                            Command::Play
                        };
                        drop(session.execute(command.into()));
                    }
                    Some(Action::TapTempo) => {
                        self.leds.set(Button::Tempo, Level::Bright);
                        self.tap(now, session, display);
                        return true;
                    }
                    None => (),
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
