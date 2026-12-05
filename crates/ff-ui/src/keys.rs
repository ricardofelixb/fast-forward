use egui::{Context, Event, Key, Modifiers};
use ff_engine::Status;

use crate::patch_panel;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Action {
    Run(&'static str, &'static [&'static str]),
    Toggle(&'static str, &'static str, fn(&Status) -> bool),
    Move(i8),
    Track(&'static str),
    Volume(f64),
    Prompt(&'static str),
    Rename,
    Save,
    Help,
    PatchPanel,
    Escape,
    Quit,
}

struct Binding(&'static [Key], Modifiers, &'static str, Action);

#[derive(Clone, Copy, Debug)]
pub(crate) enum PatchAction {
    Row,
    Step(bool),
    Exact,
}

// The first key moves toward the start, the second toward the end.
struct PatchBinding(Key, Key, Modifiers, PatchAction, &'static str);

const PATCH_KEYS: &[PatchBinding] = &[
    PatchBinding(
        Key::ArrowUp,
        Key::ArrowDown,
        Modifiers::NONE,
        PatchAction::Row,
        "Up/Down        Select parameter",
    ),
    PatchBinding(
        Key::ArrowLeft,
        Key::ArrowRight,
        Modifiers::NONE,
        PatchAction::Step(false),
        "Left/Right     Nudge value",
    ),
    PatchBinding(
        Key::ArrowLeft,
        Key::ArrowRight,
        Modifiers::SHIFT,
        PatchAction::Step(true),
        "Shift+Left/Right  Nudge by a large step",
    ),
    PatchBinding(
        Key::Enter,
        Key::Enter,
        Modifiers::NONE,
        PatchAction::Exact,
        "Enter          Type an exact value",
    ),
];

const CTRL_SHIFT: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::CTRL
};
const KEYS: &[Binding] = &[
    Binding(
        &[Key::Space],
        Modifiers::NONE,
        "Space     Play / stop",
        Action::Toggle("play", "stop", |s| s.transport.playing),
    ),
    Binding(
        &[Key::R],
        Modifiers::NONE,
        "R         Record",
        Action::Run("record", &[]),
    ),
    Binding(
        &[Key::L],
        Modifiers::NONE,
        "L         Loop on / off",
        Action::Toggle("loop on", "loop off", |s| s.transport.loop_region.on),
    ),
    Binding(
        &[Key::C],
        Modifiers::NONE,
        "C         Click on / off",
        Action::Toggle("click on", "click off", |s| s.click),
    ),
    Binding(
        &[Key::Home],
        Modifiers::NONE,
        "Home      Seek to start",
        Action::Run("seek", &["0"]),
    ),
    Binding(
        &[Key::J, Key::ArrowDown],
        Modifiers::NONE,
        "J / Down  Next track",
        Action::Move(1),
    ),
    Binding(
        &[Key::K, Key::ArrowUp],
        Modifiers::NONE,
        "K / Up    Previous track",
        Action::Move(-1),
    ),
    Binding(
        &[Key::A],
        Modifiers::NONE,
        "A         Add track",
        Action::Run("track add", &[]),
    ),
    Binding(
        &[Key::Delete],
        Modifiers::NONE,
        "Delete    Remove track",
        Action::Track("track remove"),
    ),
    Binding(
        &[Key::M],
        Modifiers::NONE,
        "M         Mute / unmute",
        Action::Track("track mute"),
    ),
    Binding(
        &[Key::Minus],
        Modifiers::NONE,
        "-         Volume down 1 dB",
        Action::Volume(-1.0),
    ),
    Binding(
        &[Key::Equals],
        Modifiers::NONE,
        "=         Volume up 1 dB",
        Action::Volume(1.0),
    ),
    Binding(
        &[Key::N],
        Modifiers::NONE,
        "N         Rename track",
        Action::Rename,
    ),
    Binding(
        &[Key::T],
        Modifiers::NONE,
        "T         Set tempo",
        Action::Prompt("tempo set"),
    ),
    Binding(
        &[Key::Z],
        Modifiers::CTRL,
        "Ctrl+Z    Undo",
        Action::Run("undo", &[]),
    ),
    Binding(
        &[Key::Z],
        CTRL_SHIFT,
        "Ctrl+Shift+Z  Redo",
        Action::Run("redo", &[]),
    ),
    Binding(&[Key::S], Modifiers::CTRL, "Ctrl+S    Save", Action::Save),
    Binding(
        &[Key::Colon],
        Modifiers::NONE,
        ":         Command prompt",
        Action::Prompt(""),
    ),
    Binding(
        &[Key::Questionmark],
        Modifiers::NONE,
        "?         Show / hide keys",
        Action::Help,
    ),
    Binding(
        &[Key::I],
        Modifiers::NONE,
        "I         Show / hide patch panel",
        Action::PatchPanel,
    ),
    Binding(
        &[Key::Escape],
        Modifiers::NONE,
        "Esc       Close prompt or overlay",
        Action::Escape,
    ),
    Binding(&[Key::Q], Modifiers::NONE, "Q         Quit", Action::Quit),
];

/// The registry commands addressed by the key table.
pub fn shortcut_commands() -> impl Iterator<Item = &'static str> {
    KEYS.iter()
        .flat_map(|binding| match binding.3 {
            Action::Run(name, _) | Action::Track(name) | Action::Prompt(name) => [name, ""],
            Action::Toggle(on, off, _) => [on, off],
            Action::Move(_) => ["track arm", ""],
            Action::Volume(_) => ["track volume", ""],
            Action::Rename => ["track rename", ""],
            Action::Save => ["save", ""],
            Action::Quit => ["quit", ""],
            Action::Help | Action::PatchPanel | Action::Escape => ["", ""],
        })
        .filter(|name| !name.is_empty())
        .chain(patch_panel::COMMANDS.iter().copied())
}

pub(crate) fn help() -> String {
    const ROLL: &str = "\n\nTab            Focus next visible panel\n\nPiano roll\nArrows         Move cell cursor\nPage Up/Down   Move cursor an octave\nEnter          Add or select note\nShift+Arrows   Move selected notes\nAlt+Left/Right Shorten / lengthen notes\n, / .          Lower / raise velocity by 10\nDelete / Backspace  Remove selected notes\nCtrl+A / Esc   Select all / clear or cancel drag\n[ / ]          Finer / coarser grid\nCtrl+= / -     Zoom time\nP              Seek to cursor\nShift+L        Set loop from selection";
    let mut text = KEYS.iter().map(|b| b.2).collect::<Vec<_>>().join("\n");
    text.push_str(ROLL);
    text.push_str("\n\nPatch panel");
    for binding in PATCH_KEYS {
        text.push('\n');
        text.push_str(binding.4);
    }
    text.push_str("\nY / Esc        Copy factory patch and edit / cancel");
    text
}

pub(crate) fn patch_pressed(ctx: &Context) -> Option<(PatchAction, i8)> {
    take_shortcut(ctx, |event| {
        let Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } = event
        else {
            return None;
        };
        PATCH_KEYS.iter().find_map(|binding| {
            if !modifiers.matches_exact(binding.2) {
                return None;
            }
            if *key == binding.0 {
                Some((binding.3, -1))
            } else if *key == binding.1 {
                Some((binding.3, 1))
            } else {
                None
            }
        })
    })
}

pub(crate) fn patch_answer(ctx: &Context) -> Option<bool> {
    take_shortcut(ctx, |event| match event {
        Event::Key {
            key: key @ (Key::Y | Key::Escape),
            pressed: true,
            repeat: false,
            modifiers,
            ..
        } if modifiers.matches_exact(Modifiers::NONE) => Some(*key == Key::Y),
        _ => None,
    })
}

pub(crate) fn pressed(ctx: &Context) -> Option<Action> {
    take_shortcut(ctx, |event| {
        let (key, mut modifiers) = match event {
            Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } => (*key, *modifiers),
            Event::Text(text) if text == ":" => (Key::Colon, Modifiers::NONE),
            Event::Text(text) if text == "?" => (Key::Questionmark, Modifiers::NONE),
            _ => return None,
        };
        // These printable symbols may be unshifted on non-US layouts.
        if matches!(key, Key::Colon | Key::Questionmark) {
            modifiers.shift = false;
        }
        KEYS.iter()
            .find(|b| b.0.contains(&key) && modifiers.matches_exact(b.1))
            .map(|b| b.3)
    })
}

pub(crate) fn save_answer(ctx: &Context) -> bool {
    take_shortcut(ctx, |event| {
        matches!(event, Event::Key { key: Key::S, pressed: true, modifiers, .. }
            if modifiers.matches_logically(Modifiers::NONE))
        .then_some(())
    })
    .is_some()
}

pub(crate) fn take_shortcut<T>(ctx: &Context, action: impl Fn(&Event) -> Option<T>) -> Option<T> {
    ctx.input_mut(|input| {
        let (index, action) = input
            .events
            .iter()
            .enumerate()
            .find_map(|(index, event)| action(event).map(|action| (index, action)))?;
        let event = input.events.remove(index);
        // egui-winit puts a printable key's text immediately after its key event.
        // Consume that pair, not text from later keystrokes in the same frame.
        if matches!(event, Event::Key { modifiers, .. }
            if !modifiers.ctrl && !modifiers.command && !modifiers.mac_cmd)
            && matches!(input.events.get(index), Some(Event::Text(_)))
        {
            input.events.remove(index);
        }
        Some(action)
    })
}
