use egui::{Context, Event, Key, Modifiers};
use ff_engine::{SessionHandle, midi::MidiRouter};

use super::{Action, KEYBOARD_MIDI_KEY, bound_action, take_shortcut};

const NOTES: [Key; 17] = {
    use Key::{A, D, E, F, G, H, J, K, L, O, P, S, Semicolon, T, U, W, Y};
    [A, W, S, E, D, F, T, G, Y, H, U, J, K, O, L, P, Semicolon]
};
const DEFAULT_OCTAVE: u8 = 3;
const MAX_OCTAVE: u8 = 8; // The highest mapped note is E9 (124).
const VELOCITY: u8 = 100;

#[derive(Debug)]
pub(crate) struct KeyboardMidi {
    router: Option<MidiRouter>,
    octave: u8,
    // Physical key identity only for matching releases, even if modifiers changed.
    held: [Option<Key>; NOTES.len()],
}

enum Input {
    Toggle,
    Octave(i8),
    Press(usize, Key),
    Release(usize),
    Ignore,
}

impl Default for KeyboardMidi {
    fn default() -> Self {
        Self {
            router: None,
            octave: DEFAULT_OCTAVE,
            held: [None; NOTES.len()],
        }
    }
}

impl KeyboardMidi {
    pub(crate) fn octave(&self) -> Option<u8> {
        self.router.as_ref().map(|_| self.octave)
    }

    pub(crate) fn input(
        &mut self,
        ctx: &Context,
        handle: &SessionHandle,
        editor: bool,
        patch: bool,
    ) {
        if !ctx.input(|input| input.focused && !input.events.contains(&Event::WindowFocused(false)))
        {
            self.release_all();
            return;
        }
        let editor = editor && !ctx.text_edit_focused();
        loop {
            let mut capture = editor;
            let Some(input) = take_shortcut(ctx, |event| {
                // The opener and the first typed character can arrive in one frame.
                capture &= !starts_text_input(event, patch);
                self.key(event, capture)
            }) else {
                break;
            };
            match input {
                Input::Toggle => {
                    if self.router.is_some() {
                        self.release_all();
                        self.router = None;
                    } else {
                        self.router = handle.midi_router();
                    }
                }
                Input::Octave(delta) => {
                    let octave = self.octave.saturating_add_signed(delta).min(MAX_OCTAVE);
                    if self.octave != octave {
                        self.release_all();
                        self.octave = octave;
                    }
                }
                Input::Press(index, key) => {
                    self.held[index] = Some(key);
                    self.note(index, VELOCITY);
                }
                Input::Release(index) => {
                    self.held[index] = None;
                    self.note(index, 0);
                }
                Input::Ignore => {}
            }
        }
    }

    fn key(&self, event: &Event, capture: bool) -> Option<Input> {
        let Event::Key {
            key,
            physical_key,
            pressed,
            repeat,
            modifiers,
        } = *event
        else {
            return None;
        };
        let identity = physical_key.unwrap_or(key);
        if !pressed {
            return self
                .held
                .iter()
                .position(|held| *held == Some(identity))
                .map(Input::Release);
        }
        if !capture {
            return None;
        }
        let (toggle, mods, _) = KEYBOARD_MIDI_KEY;
        if key == toggle && modifiers.matches_exact(mods) {
            return Some(if repeat { Input::Ignore } else { Input::Toggle });
        }
        if self.router.is_none()
            || modifiers.ctrl
            || modifiers.alt
            || modifiers.command
            || modifiers.mac_cmd
        {
            return None;
        }
        match key {
            Key::M => Some(Input::Ignore),
            Key::Z | Key::X if repeat => Some(Input::Ignore),
            Key::Z => Some(Input::Octave(-1)),
            Key::X => Some(Input::Octave(1)),
            _ => NOTES.iter().position(|note| *note == key).map(|index| {
                if repeat || self.held[index].is_some() {
                    Input::Ignore
                } else {
                    Input::Press(index, identity)
                }
            }),
        }
    }

    fn release_all(&mut self) {
        for index in 0..self.held.len() {
            if self.held[index].take().is_some() {
                self.note(index, 0);
            }
        }
    }

    fn note(&mut self, index: usize, velocity: u8) {
        if let Some(router) = &mut self.router {
            let semitones = u8::try_from(index).expect("keyboard spans 17 semitones");
            router.handle(&[0x90, 12 * (self.octave + 1) + semitones, velocity]);
        }
    }
}

fn starts_text_input(event: &Event, patch: bool) -> bool {
    matches!(
        bound_action(event, true),
        Some(Action::Prompt("") | Action::Rename)
    ) || patch
        && matches!(event, Event::Key {
            pressed: true, repeat: false, key: Key::Enter | Key::R, modifiers, ..
        } if modifiers.matches_exact(Modifiers::NONE))
}
