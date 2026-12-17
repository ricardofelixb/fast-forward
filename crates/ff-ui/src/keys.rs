use egui::{Context, Event, Key, Modifiers};
use ff_engine::Status;

use crate::{patch_panel, patch_panel::kit, patch_picker};

mod help;
mod keyboard_midi;
pub(crate) use help::{Help, HelpContext};
pub(crate) use keyboard_midi::KeyboardMidi;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Action {
    Run(&'static str, &'static [&'static str]),
    Toggle(&'static str, &'static str, fn(&Status) -> bool),
    Move(i8),
    Reorder(i8),
    Track(&'static str),
    Hum,
    Solo,
    Pan(f64),
    Volume(f64),
    Prompt(&'static str),
    Rename,
    File(FileAction),
    Help,
    PatchPanel,
    TrackEffects,
    Mixer,
    PatchPicker,
    ResizeDrawer(i8),
    Escape,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum FileAction {
    Open,
    Save,
}

type HelpRow = (&'static str, &'static str);

const SETTINGS_KEY: (Key, Modifiers, HelpRow) = (
    Key::Comma,
    Modifiers::CTRL,
    ("Ctrl+,", "Audio input and output settings"),
);

const KEYBOARD_MIDI_KEY: (Key, Modifiers, HelpRow) = (
    Key::M,
    Modifiers::SHIFT,
    ("Shift+M", "Toggle keyboard MIDI"),
);

const AB_SWITCH_KEY: (Key, Modifiers, HelpRow) = (
    Key::A,
    Modifiers::ALT,
    ("Alt+A", "Switch A/B audition side"),
);

pub(crate) fn ab_switch_pressed(ctx: &Context) -> bool {
    let (bound, mods, _) = AB_SWITCH_KEY;
    take_shortcut(ctx, |event| {
        matches!(event, Event::Key { key, pressed: true, repeat: false, modifiers, .. }
            if *key == bound && modifiers.matches_exact(mods))
        .then_some(())
    })
    .is_some()
}

struct Binding(&'static [Key], Modifiers, HelpRow, Action);

#[derive(Clone, Copy, Debug)]
pub(crate) enum PatchAction {
    Row,
    Step(bool),
    Exact,
    Routing,
}

// The first key moves toward the start, the second toward the end.
struct PatchBinding(Key, Key, Modifiers, PatchAction, HelpRow);

const PATCH_KEYS: &[PatchBinding] = &[
    PatchBinding(
        Key::ArrowUp,
        Key::ArrowDown,
        Modifiers::NONE,
        PatchAction::Row,
        ("Up/Down", "Select parameter"),
    ),
    PatchBinding(
        Key::ArrowLeft,
        Key::ArrowRight,
        Modifiers::NONE,
        PatchAction::Step(false),
        ("Left/Right", "Nudge value"),
    ),
    PatchBinding(
        Key::ArrowLeft,
        Key::ArrowRight,
        Modifiers::SHIFT,
        PatchAction::Step(true),
        ("Shift+Left/Right", "Nudge by a large step"),
    ),
    PatchBinding(
        Key::Enter,
        Key::Enter,
        Modifiers::NONE,
        PatchAction::Exact,
        ("Enter", "Type an exact value"),
    ),
    PatchBinding(
        Key::R,
        Key::R,
        Modifiers::ALT,
        PatchAction::Routing,
        ("Alt+R", "Show / hide routing"),
    ),
];

#[derive(Clone, Copy, Debug)]
pub(crate) enum PickerAction {
    Category(i8),
    Move(i8),
    First,
    Last,
    Choose,
    Hear,
    Delete,
    Search,
    ClearOrClose,
    Close,
}

struct PickerBinding(&'static [Key], PickerAction, Option<HelpRow>);

const PICKER_KEYS: &[PickerBinding] = &[
    PickerBinding(
        &[Key::ArrowLeft],
        PickerAction::Category(-1),
        Some(("Left / Right", "Browse categories or click one")),
    ),
    // Both directions share the same help row.
    PickerBinding(&[Key::ArrowRight], PickerAction::Category(1), None),
    PickerBinding(
        &[Key::ArrowUp, Key::K],
        PickerAction::Move(-1),
        Some(("Up / K", "Previous instrument")),
    ),
    PickerBinding(
        &[Key::ArrowDown, Key::J],
        PickerAction::Move(1),
        Some(("Down / J", "Next instrument")),
    ),
    PickerBinding(
        &[Key::Home],
        PickerAction::First,
        Some(("Home / End", "First / last instrument")),
    ),
    PickerBinding(&[Key::End], PickerAction::Last, None),
    PickerBinding(
        &[Key::Enter],
        PickerAction::Choose,
        Some(("Enter", "Assign highlighted instrument")),
    ),
    PickerBinding(
        &[Key::Space],
        PickerAction::Hear,
        Some(("Space", "Hear the highlighted patch")),
    ),
    PickerBinding(
        &[Key::Delete, Key::Backspace],
        PickerAction::Delete,
        Some(("Del / Backspace", "Delete highlighted sound")),
    ),
    PickerBinding(
        &[Key::Slash],
        PickerAction::Search,
        Some(("/ or Ctrl+F", "Focus search")),
    ),
    PickerBinding(
        &[Key::Escape],
        PickerAction::ClearOrClose,
        Some(("Esc / B", "Close; Esc clears search first")),
    ),
    PickerBinding(&[Key::B], PickerAction::Close, None),
];

const CTRL_SHIFT: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::CTRL
};
const KEYS: &[Binding] = &[
    Binding(
        &[Key::Space],
        Modifiers::NONE,
        ("Space", "Play from playhead / stop"),
        Action::Toggle("play", "stop", |s| s.transport.playing),
    ),
    Binding(
        &[Key::R],
        Modifiers::NONE,
        ("R", "Record"),
        Action::Run("record", &[]),
    ),
    Binding(
        &[Key::L],
        Modifiers::NONE,
        ("L", "Loop on / off"),
        Action::Toggle("loop on", "loop off", |s| s.transport.loop_region.on),
    ),
    Binding(
        &[Key::C],
        Modifiers::NONE,
        ("C", "Click on / off"),
        Action::Toggle("click on", "click off", |s| s.click),
    ),
    Binding(
        &[Key::Home],
        Modifiers::NONE,
        ("Home", "Seek to start"),
        Action::Run("seek", &["0"]),
    ),
    Binding(
        &[Key::T],
        Modifiers::NONE,
        ("T", "Set tempo"),
        Action::Prompt("tempo set"),
    ),
    Binding(
        &[Key::Z],
        Modifiers::CTRL,
        ("Ctrl+Z", "Undo"),
        Action::Run("undo", &[]),
    ),
    Binding(
        &[Key::Z],
        CTRL_SHIFT,
        ("Ctrl+Shift+Z", "Redo"),
        Action::Run("redo", &[]),
    ),
    Binding(
        &[Key::O],
        Modifiers::CTRL,
        ("Ctrl+O", "Open song"),
        Action::File(FileAction::Open),
    ),
    Binding(
        &[Key::S],
        Modifiers::CTRL,
        ("Ctrl+S", "Save song"),
        Action::File(FileAction::Save),
    ),
    Binding(
        &[Key::Colon],
        Modifiers::NONE,
        (":", "Command prompt"),
        Action::Prompt(""),
    ),
    Binding(
        &[Key::Questionmark],
        Modifiers::NONE,
        ("?", "Show / hide keys"),
        Action::Help,
    ),
    Binding(
        &[Key::I],
        Modifiers::NONE,
        ("I", "Toggle detail view (Device)"),
        Action::PatchPanel,
    ),
    Binding(
        &[Key::E],
        Modifiers::ALT,
        ("Alt+E", "Focus track or return effects"),
        Action::TrackEffects,
    ),
    Binding(
        &[Key::X],
        Modifiers::NONE,
        ("X", "Toggle separate mixer panel"),
        Action::Mixer,
    ),
    Binding(
        &[Key::A],
        Modifiers::NONE,
        ("A", "Add MIDI track"),
        Action::Run("track add", &[]),
    ),
    Binding(
        &[Key::A],
        Modifiers::SHIFT,
        ("Shift+A", "Add audio track"),
        Action::Run("track add", &["--audio"]),
    ),
    Binding(
        &[Key::ArrowUp],
        CTRL_SHIFT,
        ("Ctrl+Shift+Up", "Move selected track up"),
        Action::Reorder(-1),
    ),
    Binding(
        &[Key::ArrowDown],
        CTRL_SHIFT,
        ("Ctrl+Shift+Down", "Move selected track down"),
        Action::Reorder(1),
    ),
    Binding(
        &[Key::ArrowUp],
        Modifiers::ALT,
        ("Alt+Up", "Grow detail or mixer drawer"),
        Action::ResizeDrawer(1),
    ),
    Binding(
        &[Key::ArrowDown],
        Modifiers::ALT,
        ("Alt+Down", "Shrink detail or mixer drawer"),
        Action::ResizeDrawer(-1),
    ),
    Binding(
        &[Key::Escape],
        Modifiers::NONE,
        ("Esc", "Dismiss, close panel, cancel"),
        Action::Escape,
    ),
];

const HUM_KEY: Binding = Binding(
    &[Key::H],
    Modifiers::NONE,
    ("H", "Toggle Hum to MIDI"),
    Action::Hum,
);

const TRACK_KEYS: &[Binding] = &[
    Binding(
        &[Key::J, Key::ArrowDown],
        Modifiers::NONE,
        ("J / Down", "Next track"),
        Action::Move(1),
    ),
    Binding(
        &[Key::K, Key::ArrowUp],
        Modifiers::NONE,
        ("K / Up", "Previous track"),
        Action::Move(-1),
    ),
    Binding(
        &[Key::M],
        Modifiers::NONE,
        ("M", "Mute / unmute"),
        Action::Track("track mute"),
    ),
    HUM_KEY,
    Binding(
        &[Key::S],
        Modifiers::NONE,
        ("S", "Solo / unsolo"),
        Action::Solo,
    ),
    Binding(
        &[Key::OpenBracket],
        Modifiers::NONE,
        ("[", "Pan left 0.1"),
        Action::Pan(-1.0),
    ),
    Binding(
        &[Key::CloseBracket],
        Modifiers::NONE,
        ("]", "Pan right 0.1"),
        Action::Pan(1.0),
    ),
    Binding(
        &[Key::Minus],
        Modifiers::NONE,
        ("-", "Volume down 1 dB"),
        Action::Volume(-1.0),
    ),
    Binding(
        &[Key::Equals],
        Modifiers::NONE,
        ("=", "Volume up 1 dB"),
        Action::Volume(1.0),
    ),
    Binding(
        &[Key::N],
        Modifiers::NONE,
        ("N", "Rename track"),
        Action::Rename,
    ),
    Binding(
        &[Key::B],
        Modifiers::NONE,
        ("B", "Choose instrument"),
        Action::PatchPicker,
    ),
];

pub(crate) enum TimelineKey {
    Clipboard(ClipboardKey),
    Edit(TimelineShortcut),
    Run(&'static str, &'static [&'static str]),
}

#[derive(Clone, Copy)]
pub(crate) enum TimelineShortcut {
    Move(i8),
    MoveBeat(i8),
    JumpPoint(i8),
    Zoom(f64),
    Seek,
    AutomationMode,
    NextAutomationTarget,
    SearchAutomationParams,
    Automation(AutomationEdit),
    Enter,
    ImportAudio,
    AudioGain,
    AudioFade,
    AudioCrossfade,
    StepAudioGain(i8),
    TrimStart(i8),
    Remove,
    MoveClip(i8),
    MoveClipTrack(i8),
    Copy,
    MuteClips,
    SplitClips,
    Resize(i8),
    Repeat(i8),
    SongLoop,
}

#[derive(Clone, Copy)]
pub(crate) enum AutomationEdit {
    Add,
    StepValue(f64),
    MovePoint(f64),
    ExactValue,
    Remove,
    Clear,
    Toggle,
}

struct TimelineBinding(
    Modifiers,
    &'static [(Key, TimelineShortcut)],
    HelpRow,
    &'static [&'static str],
);

const TIMELINE_KEYS: &[TimelineBinding] = {
    use TimelineShortcut as S;
    &[
        TimelineBinding(
            Modifiers::NONE,
            &[(Key::ArrowLeft, S::Move(-1)), (Key::ArrowRight, S::Move(1))],
            ("Left / Right", "Move bar cursor"),
            &[],
        ),
        TimelineBinding(
            Modifiers::CTRL,
            &[
                (Key::Equals, S::Zoom(2.0)),
                (Key::Plus, S::Zoom(2.0)),
                (Key::Minus, S::Zoom(0.5)),
            ],
            ("Ctrl+= / Ctrl+-", "Zoom at bar cursor"),
            &[],
        ),
        TimelineBinding(
            Modifiers::NONE,
            &[(Key::P, S::Seek)],
            ("P", "Seek to bar cursor"),
            &["seek"],
        ),
        TimelineBinding(
            Modifiers::NONE,
            &[(Key::Enter, S::Enter)],
            ("Enter", "Open clip view (add if empty)"),
            &["clip add"],
        ),
        TimelineBinding(
            Modifiers::NONE,
            &[(Key::O, S::ImportAudio)],
            ("O", "Pick audio to import at bar cursor"),
            &["audio import"],
        ),
        TimelineBinding(
            Modifiers::NONE,
            &[(Key::G, S::AudioGain)],
            ("G", "Set audio clip gain"),
            &["audio gain"],
        ),
        TimelineBinding(
            Modifiers::NONE,
            &[(Key::F, S::AudioFade)],
            ("F", "Set audio clip fades"),
            &["audio fade"],
        ),
        TimelineBinding(
            Modifiers::SHIFT,
            &[(Key::F, S::AudioCrossfade)],
            ("Shift+F", "Set incoming crossfade"),
            &["audio crossfade"],
        ),
        TimelineBinding(
            Modifiers::CTRL,
            &[
                (Key::ArrowUp, S::StepAudioGain(1)),
                (Key::ArrowDown, S::StepAudioGain(-1)),
            ],
            ("Ctrl+Up/Down", "Raise / lower audio clip gain by 1 dB"),
            &["audio gain"],
        ),
        TimelineBinding(
            Modifiers {
                alt: true,
                shift: true,
                ..Modifiers::NONE
            },
            &[
                (Key::ArrowLeft, S::TrimStart(-1)),
                (Key::ArrowRight, S::TrimStart(1)),
            ],
            ("Alt+Shift+Left/Right", "Trim audio clip start by one bar"),
            &["clip move", "clip length", "audio offset"],
        ),
        TimelineBinding(
            Modifiers::SHIFT,
            &[
                (Key::ArrowLeft, S::MoveClip(-1)),
                (Key::ArrowRight, S::MoveClip(1)),
            ],
            ("Shift+Left/Right", "Move clip by one bar"),
            &["clip move"],
        ),
        TimelineBinding(
            Modifiers::SHIFT,
            &[
                (Key::ArrowUp, S::MoveClipTrack(-1)),
                (Key::ArrowDown, S::MoveClipTrack(1)),
            ],
            ("Shift+Up/Down", "Move clip to adjacent track"),
            &["clip move", "track arm"],
        ),
        TimelineBinding(
            Modifiers::NONE,
            &[(Key::Num0, S::MuteClips)],
            ("0", "Disable / enable selected clips"),
            &["clip mute"],
        ),
        TimelineBinding(
            Modifiers::CTRL,
            &[(Key::D, S::Copy)],
            ("Ctrl+D", "Duplicate clip after its span"),
            &["clip copy"],
        ),
        TimelineBinding(
            Modifiers::CTRL,
            &[(Key::E, S::SplitClips)],
            ("Ctrl+E", "Split selected clips at the playhead"),
            &["clip split"],
        ),
        TimelineBinding(
            Modifiers::ALT,
            &[
                (Key::ArrowLeft, S::Resize(-1)),
                (Key::ArrowRight, S::Resize(1)),
            ],
            ("Alt+Left/Right", "Resize clip by one bar"),
            &["clip length"],
        ),
        TimelineBinding(
            Modifiers::NONE,
            &[(Key::Comma, S::Repeat(-1)), (Key::Period, S::Repeat(1))],
            (", / .", "Fewer / more clip repeats"),
            &["clip loop"],
        ),
        TimelineBinding(
            Modifiers::NONE,
            &[(Key::Delete, S::Remove), (Key::Backspace, S::Remove)],
            ("Delete / Backspace", "Remove slice, clip(s), or track"),
            &["clip remove", "track remove"],
        ),
        TimelineBinding(
            Modifiers::SHIFT,
            &[(Key::L, S::SongLoop)],
            ("Shift+L", "Set loop to clip span"),
            &["loop set"],
        ),
    ]
};

const AUTOMATION_MODE_KEYS: &[TimelineBinding] = &[
    TimelineBinding(
        Modifiers::NONE,
        &[(Key::E, TimelineShortcut::AutomationMode)],
        ("E", "Automation mode"),
        &[],
    ),
    TimelineBinding(
        Modifiers::NONE,
        &[(Key::V, TimelineShortcut::NextAutomationTarget)],
        ("V", "Next automation target"),
        &[],
    ),
    TimelineBinding(
        Modifiers::SHIFT,
        &[(Key::V, TimelineShortcut::SearchAutomationParams)],
        ("Shift+V", "Search automation controls"),
        &["plugin param list"],
    ),
];

const AUTOMATION_KEYS: &[TimelineBinding] = {
    use AutomationEdit as E;
    use TimelineShortcut::{self as S, Automation as Edit};
    &[
        TimelineBinding(
            Modifiers::NONE,
            &[(Key::ArrowLeft, S::Move(-1)), (Key::ArrowRight, S::Move(1))],
            ("Left / Right", "Move cursor one bar"),
            &[],
        ),
        TimelineBinding(
            Modifiers::ALT,
            &[
                (Key::ArrowLeft, S::MoveBeat(-1)),
                (Key::ArrowRight, S::MoveBeat(1)),
            ],
            ("Alt+Left/Right", "Move cursor one beat"),
            &[],
        ),
        TimelineBinding(
            Modifiers::NONE,
            &[
                (Key::Comma, S::JumpPoint(-1)),
                (Key::Period, S::JumpPoint(1)),
            ],
            (", / .", "Previous / next breakpoint"),
            &[],
        ),
        TimelineBinding(
            Modifiers::NONE,
            &[(Key::Enter, Edit(E::Add))],
            ("Enter", "Add breakpoint at envelope value"),
            &["automation set"],
        ),
        TimelineBinding(
            Modifiers::NONE,
            &[
                (Key::ArrowUp, Edit(E::StepValue(1.0))),
                (Key::ArrowDown, Edit(E::StepValue(-1.0))),
            ],
            ("Up / Down", "Raise / lower by 1 dB or semitone"),
            &["automation move", "automation set"],
        ),
        TimelineBinding(
            Modifiers::SHIFT,
            &[
                (Key::ArrowUp, Edit(E::StepValue(0.1))),
                (Key::ArrowDown, Edit(E::StepValue(-0.1))),
            ],
            ("Shift+Up/Down", "Raise / lower by 0.1 dB or 10 cents"),
            &[],
        ),
        TimelineBinding(
            Modifiers::SHIFT,
            &[
                (Key::ArrowLeft, Edit(E::MovePoint(-4.0))),
                (Key::ArrowRight, Edit(E::MovePoint(4.0))),
            ],
            ("Shift+Left/Right", "Move breakpoint one bar"),
            &["automation move"],
        ),
        TimelineBinding(
            Modifiers::ALT.plus(Modifiers::SHIFT),
            &[
                (Key::ArrowLeft, Edit(E::MovePoint(-1.0))),
                (Key::ArrowRight, Edit(E::MovePoint(1.0))),
            ],
            ("Alt+Shift+Left/Right", "Move breakpoint one beat"),
            &[],
        ),
        TimelineBinding(
            Modifiers::NONE,
            &[(Key::G, Edit(E::ExactValue))],
            ("G", "Type an exact breakpoint value"),
            &["automation set"],
        ),
        TimelineBinding(
            Modifiers::NONE,
            &[
                (Key::Delete, Edit(E::Remove)),
                (Key::Backspace, Edit(E::Remove)),
            ],
            ("Delete / Backspace", "Remove breakpoint"),
            &["automation remove"],
        ),
        TimelineBinding(
            Modifiers::CTRL,
            &[(Key::Backspace, Edit(E::Clear))],
            ("Ctrl+Backspace", "Remove lane"),
            &["automation clear"],
        ),
        TimelineBinding(
            Modifiers::NONE,
            &[(Key::U, Edit(E::Toggle))],
            ("U", "Switch lane off / on"),
            &["automation enable"],
        ),
    ]
};

#[derive(Clone, Copy)]
pub(crate) enum MixerKey {
    Strip(i8),
    Row(i8),
    Step(f64),
    Reset,
    Mute,
    Solo,
    Limiter,
    AddReturn,
    RemoveStrip,
}

type MixerBinding = (
    Modifiers,
    &'static [(Key, MixerKey)],
    HelpRow,
    &'static [&'static str],
);

const MIXER_KEYS: &[MixerBinding] = {
    use MixerKey as M;
    &[
        (
            Modifiers::NONE,
            &[
                (Key::ArrowLeft, M::Strip(-1)),
                (Key::ArrowRight, M::Strip(1)),
            ],
            ("Left/Right", "Select strip and arm tracks"),
            &["track arm"],
        ),
        (
            Modifiers::NONE,
            &[(Key::ArrowUp, M::Row(-1)), (Key::ArrowDown, M::Row(1))],
            ("Up/Down", "Select volume, pan or send"),
            &[],
        ),
        (
            Modifiers::NONE,
            &[(Key::Minus, M::Step(-1.0)), (Key::Equals, M::Step(1.0))],
            ("- / =", "Step level or pan; add send"),
            &[
                "track volume",
                "return volume",
                "master volume",
                "track pan",
                "return pan",
                "send set",
            ],
        ),
        (
            Modifiers::NONE,
            &[(Key::Num0, M::Reset)],
            ("0", "Reset fader or remove send"),
            &[
                "track volume",
                "return volume",
                "master volume",
                "track pan",
                "return pan",
                "send remove",
            ],
        ),
        (
            Modifiers::NONE,
            &[(Key::M, M::Mute)],
            ("M", "Toggle mute"),
            &["track mute", "return mute"],
        ),
        (
            Modifiers::NONE,
            &[(Key::S, M::Solo)],
            ("S", "Toggle track solo"),
            &["track solo"],
        ),
        (
            Modifiers::SHIFT,
            &[(Key::L, M::Limiter)],
            ("Shift+L", "Toggle master limiter"),
            &["master limiter"],
        ),
        (
            Modifiers::SHIFT,
            &[(Key::R, M::AddReturn)],
            ("Shift+R", "Add a reverb return"),
            &["return add"],
        ),
        (
            Modifiers::NONE,
            &[
                (Key::Delete, M::RemoveStrip),
                (Key::Backspace, M::RemoveStrip),
            ],
            ("Delete / Backspace", "Remove selected track or return"),
            &["track remove", "return remove"],
        ),
    ]
};

fn bindings() -> impl Iterator<Item = &'static Binding> {
    KEYS.iter().chain(TRACK_KEYS)
}

/// The registry commands addressed by the key table.
pub fn shortcut_commands() -> impl Iterator<Item = &'static str> {
    bindings()
        .flat_map(|binding| match binding.3 {
            Action::Run(name, _) | Action::Track(name) | Action::Prompt(name) => [name, ""],
            Action::Toggle(on, off, _) => [on, off],
            Action::Hum => ["hum enable", "hum disable"],
            Action::Move(_) => ["track arm", ""],
            Action::Reorder(_) => ["track move", ""],
            Action::Volume(_) => ["track volume", ""],
            Action::Solo => ["track solo", ""],
            Action::Pan(_) => ["track pan", ""],
            Action::Rename => ["track rename", ""],
            Action::File(FileAction::Open) => ["open", ""],
            Action::File(FileAction::Save) => ["save", ""],
            Action::Help
            | Action::PatchPanel
            | Action::TrackEffects
            | Action::Mixer
            | Action::PatchPicker
            | Action::ResizeDrawer(_)
            | Action::Escape => ["", ""],
        })
        .filter(|name| !name.is_empty())
        .chain(
            TIMELINE_KEYS
                .iter()
                .chain(AUTOMATION_KEYS)
                .flat_map(|row| row.3.iter().copied()),
        )
        .chain(MIXER_KEYS.iter().flat_map(|row| row.3.iter().copied()))
        .chain(patch_panel::COMMANDS.iter().copied())
        .chain([
            "ab switch",
            patch_picker::ASSIGN,
            patch_picker::ASSIGN_PLUGIN,
            patch_picker::LOAD_PRESET,
            patch_picker::AUDITION,
        ])
}

fn help_pressed(ctx: &Context) -> bool {
    take_shortcut(ctx, |event| {
        matches!(bound_action(event), Some(Action::Help)).then_some(())
    })
    .is_some()
}

pub(crate) fn settings_pressed(ctx: &Context) -> bool {
    let (bound, mods, _) = SETTINGS_KEY;
    take_shortcut(ctx, |event| {
        matches!(event, Event::Key { key, pressed: true, repeat: false, modifiers, .. }
            if *key == bound && modifiers.matches_exact(mods))
        .then_some(())
    })
    .is_some()
}

pub(crate) fn timeline_pressed(ctx: &Context, automation: bool) -> Option<TimelineKey> {
    take_shortcut(ctx, |event| {
        if !automation && let Some(key) = clipboard_key(event) {
            return Some(TimelineKey::Clipboard(key));
        }
        // Import must see the new audio track; leave bare A to the global pass
        // so a preceding colon can open the prompt before that letter is handled.
        if let Some(Action::Run(name @ "track add", args @ ["--audio"])) = bound_action(event) {
            return Some(TimelineKey::Run(name, args));
        }
        let Event::Key {
            key,
            pressed: true,
            repeat,
            modifiers,
            ..
        } = event
        else {
            return None;
        };
        AUTOMATION_KEYS
            .iter()
            .filter(|_| automation)
            .chain(AUTOMATION_MODE_KEYS)
            .chain(TIMELINE_KEYS)
            .filter(|row| modifiers.matches_exact(row.0))
            .flat_map(|row| row.1)
            .find_map(|(bound, shortcut)| {
                let navigation = matches!(
                    shortcut,
                    TimelineShortcut::Move(_)
                        | TimelineShortcut::MoveBeat(_)
                        | TimelineShortcut::JumpPoint(_)
                        | TimelineShortcut::Zoom(_)
                        | TimelineShortcut::Seek
                );
                (key == bound && (!repeat || navigation)).then_some(TimelineKey::Edit(*shortcut))
            })
    })
}

pub(crate) fn picker_pressed(ctx: &Context) -> Option<PickerAction> {
    take_shortcut(ctx, |event| {
        let Event::Key {
            key,
            pressed: true,
            repeat,
            modifiers,
            ..
        } = event
        else {
            return None;
        };
        if *key == Key::F && modifiers.matches_exact(Modifiers::CTRL) && !repeat {
            return Some(PickerAction::Search);
        }
        // On some layouts the logical slash requires Shift.
        let mut modifiers = *modifiers;
        if *key == Key::Slash {
            modifiers.shift = false;
        }
        if !modifiers.matches_exact(Modifiers::NONE) {
            return None;
        }
        PICKER_KEYS.iter().find_map(|binding| {
            let navigation = matches!(
                binding.1,
                PickerAction::Category(_)
                    | PickerAction::Move(_)
                    | PickerAction::First
                    | PickerAction::Last
            );
            (binding.0.contains(key) && (!repeat || navigation)).then_some(binding.1)
        })
    })
}

pub(crate) fn kit_pressed(ctx: &Context, is_kit: bool, pad_list: bool) -> Option<kit::Action> {
    const PADS: &[(Key, kit::Action)] = &[
        (Key::C, kit::Action::Copy),
        (Key::ArrowUp, kit::Action::Move(-1)),
        (Key::ArrowDown, kit::Action::Move(1)),
        (Key::P, kit::Action::Preview),
        (Key::Insert, kit::Action::Add),
        (Key::Enter, kit::Action::Replace),
        (Key::R, kit::Action::Pitch),
        (Key::L, kit::Action::Label),
        (Key::Delete, kit::Action::Clear),
    ];
    take_shortcut(ctx, |event| {
        let Event::Key {
            key,
            modifiers,
            repeat,
            pressed: true,
            ..
        } = event
        else {
            return None;
        };
        if !repeat && *key == Key::S && modifiers.matches_exact(Modifiers::ALT) {
            return Some(kit::Action::SaveToLibrary);
        }
        if !repeat && modifiers.matches_exact(Modifiers::SHIFT) {
            return match key {
                Key::N => Some(kit::Action::New),
                Key::K => Some(kit::Action::Assign),
                _ => None,
            };
        }
        if !is_kit || !modifiers.matches_exact(Modifiers::NONE) {
            return None;
        }
        PADS.iter().find_map(|&(binding, action)| {
            let allowed = if matches!(action, kit::Action::Move(_)) {
                pad_list
            } else {
                !repeat
            };
            (binding == *key && allowed).then_some(action)
        })
    })
}

pub(crate) fn patch_pressed(ctx: &Context, exact: bool) -> Option<(PatchAction, i8)> {
    take_shortcut(ctx, |event| {
        let Event::Key {
            key,
            pressed: true,
            modifiers,
            repeat,
            ..
        } = event
        else {
            return None;
        };
        PATCH_KEYS.iter().find_map(|binding| {
            if !modifiers.matches_exact(binding.2)
                || (!exact && matches!(binding.3, PatchAction::Exact))
                || (*repeat && matches!(binding.3, PatchAction::Routing))
            {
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

pub(crate) fn mixer_pressed(ctx: &Context) -> Option<MixerKey> {
    take_shortcut(ctx, |event| {
        let Event::Key {
            key,
            pressed: true,
            repeat,
            modifiers,
            ..
        } = event
        else {
            return None;
        };
        MIXER_KEYS
            .iter()
            .filter(|row| modifiers.matches_exact(row.0))
            .flat_map(|row| row.1)
            .find_map(|(bound, action)| {
                let repeats = matches!(
                    action,
                    MixerKey::Strip(_) | MixerKey::Row(_) | MixerKey::Step(_)
                );
                (key == bound && (!repeat || repeats)).then_some(*action)
            })
    })
}

pub(crate) fn pressed(ctx: &Context) -> Option<Action> {
    take_shortcut(ctx, bound_action)
}

pub(crate) fn history_pressed(ctx: &Context) -> Option<Action> {
    take_shortcut(ctx, |event| {
        bound_action(event).filter(|action| matches!(action, Action::Run("undo" | "redo", _)))
    })
}

fn bound_action(event: &Event) -> Option<Action> {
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
    bindings()
        .find(|b| b.0.contains(&key) && modifiers.matches_exact(b.1))
        .map(|b| b.3)
}

pub(crate) fn save_answer(ctx: &Context) -> bool {
    take_shortcut(ctx, |event| {
        matches!(event, Event::Key { key: Key::S, pressed: true, modifiers, .. }
            if modifiers.matches_logically(Modifiers::NONE))
        .then_some(())
    })
    .is_some()
}

#[derive(Clone, Copy)]
pub(crate) enum ClipboardKey {
    Copy,
    Cut,
    Paste,
}

pub(crate) fn clipboard_key(event: &Event) -> Option<ClipboardKey> {
    match event {
        Event::Copy => Some(ClipboardKey::Copy),
        Event::Cut => Some(ClipboardKey::Cut),
        Event::Paste(_) => Some(ClipboardKey::Paste),
        _ if paste_key(event) => Some(ClipboardKey::Paste),
        _ => copy_or_cut(event, true),
    }
}

fn copy_or_cut(event: &Event, accept_ctrl: bool) -> Option<ClipboardKey> {
    let Event::Key {
        key,
        pressed: true,
        modifiers,
        ..
    } = *event
    else {
        return None;
    };
    let command =
        modifiers.command_only() || (accept_ctrl && modifiers.matches_exact(Modifiers::CTRL));
    match key {
        Key::Copy => Some(ClipboardKey::Copy),
        Key::Cut => Some(ClipboardKey::Cut),
        Key::C if command => Some(ClipboardKey::Copy),
        Key::X if command => Some(ClipboardKey::Cut),
        Key::Insert if cfg!(windows) && modifiers.ctrl => Some(ClipboardKey::Copy),
        Key::Delete if cfg!(windows) && modifiers.shift => Some(ClipboardKey::Cut),
        _ => None,
    }
}

pub(crate) fn forward_text_copy_or_cut(ctx: &Context) {
    ctx.input_mut(|input| {
        for event in &mut input.events {
            match copy_or_cut(event, false) {
                Some(ClipboardKey::Copy) => *event = Event::Copy,
                Some(ClipboardKey::Cut) => *event = Event::Cut,
                Some(ClipboardKey::Paste) | None => {}
            }
        }
    });
}

pub(crate) fn paste_key(event: &Event) -> bool {
    let Event::Key {
        key,
        pressed: true,
        modifiers,
        ..
    } = *event
    else {
        return false;
    };
    key == Key::Paste
        || (key == Key::V && (modifiers.command_only() || modifiers.matches_exact(Modifiers::CTRL)))
        || (cfg!(windows) && key == Key::Insert && modifiers.shift)
}

pub(crate) fn take_shortcut<T>(
    ctx: &Context,
    mut action: impl FnMut(&Event) -> Option<T>,
) -> Option<T> {
    ctx.input_mut(|input| {
        let (index, action) = input
            .events
            .iter()
            .enumerate()
            .find_map(|(index, event)| action(event).map(|action| (index, action)))?;
        let event = input.events.remove(index);
        // egui-winit puts a printable key's text immediately after its key event.
        // Consume that pair, not text from later keystrokes in the same frame.
        if matches!(event, Event::Key { pressed: true, modifiers, .. }
            if !modifiers.ctrl && !modifiers.command && !modifiers.mac_cmd)
            && matches!(input.events.get(index), Some(Event::Text(_)))
        {
            input.events.remove(index);
        }
        Some(action)
    })
}
