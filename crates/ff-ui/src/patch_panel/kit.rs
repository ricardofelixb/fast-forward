use egui::{Button, PointerButton, Ui};
use ff_core::{
    CatalogId, CatalogOrigin, Command, Kit, Pad, Pitch, Project, Track, TrackKey, TrackKind,
};
use ff_engine::Request;

use super::Edit;
use crate::{patch_picker::Mode, piano_roll::pitch_name};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Action {
    New,
    Assign,
    Copy,
    SaveToLibrary,
    Move(i8),
    Preview,
    Add,
    Replace,
    Pitch,
    Label,
    Clear,
}

#[derive(Debug)]
pub(crate) enum Form {
    Name {
        track: String,
        from: Option<String>,
        before_edit: bool,
    },
    Add {
        track: String,
        kit: String,
    },
    Pitch(PadSlot),
    Label(PadSlot),
}

impl Form {
    pub(crate) fn title(&self) -> &'static str {
        match self {
            Self::Name {
                before_edit: true, ..
            } => "Copy factory kit before editing. Name:",
            Self::Name { from: Some(_), .. } => "Copy kit. Name:",
            Self::Name { .. } => "New kit. Name:",
            Self::Add { .. } => "Receive note (name or MIDI):",
            Self::Pitch(_) => "Play pitch (name or MIDI):",
            Self::Label(_) => "Pad label:",
        }
    }

    pub(crate) fn submit(&self, project: &Project, text: &str) -> Result<Edit, String> {
        let parse_pitch = || {
            text.parse::<Pitch>()
                .map_err(|error| format!("{error} Use a note name (C4) or MIDI number (0–127)."))
        };
        Ok(match self {
            Self::Name {
                track,
                from,
                before_edit,
            } => {
                if let Some(kit) = from {
                    let owner = project.track(track).map_err(|error| error.to_string())?;
                    assigned_kit(project, owner, kit)?;
                }
                let commands = [
                    Command::KitNew {
                        name: text.into(),
                        from: from.clone(),
                    },
                    Command::TrackPatch {
                        track: track.clone(),
                        patch: text.into(),
                    },
                ];
                Edit::Batch(
                    Request::Batch((1..).zip(commands).collect()),
                    before_edit.then_some("Factory kit copied and assigned. Edit the copy now."),
                )
            }
            Self::Add { track, kit } => {
                let owner = project.track(track).map_err(|error| error.to_string())?;
                let slot = PadSlot {
                    track: owner.key(),
                    kit: kit.clone(),
                    note: parse_pitch()?,
                    replace: false,
                };
                slot.pad(project)?;
                Edit::Pick(track.clone(), Mode::Pad(slot))
            }
            Self::Pitch(slot) | Self::Label(slot) => {
                let pad = slot
                    .pad(project)?
                    .ok_or("The pad is gone. Select another pad.")?;
                Edit::Set(
                    slot.set(
                        pad.patch.clone(),
                        matches!(self, Self::Pitch(_))
                            .then(parse_pitch)
                            .transpose()?,
                        matches!(self, Self::Label(_)).then(|| text.into()),
                    ),
                )
            }
        })
    }

    fn open(self, value: Option<String>) -> Edit {
        Edit::Form(super::Form::Kit(self), value)
    }
}

fn assigned_kit<'a>(
    project: &'a Project,
    track: &Track,
    kit: &str,
) -> Result<(&'a Kit, CatalogId<'a>), String> {
    match track
        .patch()
        .and_then(|reference| project.resolve_kit(reference).ok())
    {
        Some((map, id)) if id.reference() == kit => Ok((map, id)),
        _ => Err("The track no longer uses this kit. Reopen the kit inspector.".into()),
    }
}

#[derive(Debug)]
pub(crate) struct PadSlot {
    track: TrackKey,
    kit: String,
    pub(crate) note: Pitch,
    replace: bool,
}

impl PadSlot {
    pub(super) fn existing(track: &Track, kit: CatalogId<'_>, pad: &Pad) -> Self {
        Self {
            track: track.key(),
            kit: kit.reference().into_owned(),
            note: pad.note,
            replace: true,
        }
    }

    pub(crate) fn pad<'a>(&self, project: &'a Project) -> Result<Option<&'a Pad>, String> {
        let track = project
            .track_by_key(self.track)
            .ok_or("The track is gone.")?;
        let (kit, _) = assigned_kit(project, track, &self.kit)?;
        let pad = kit.pads().iter().find(|pad| pad.note == self.note);
        match (pad, self.replace) {
            (None, true) => Err("The pad is gone. Select another pad.".into()),
            (Some(_), false) => Err(format!(
                "MIDI {} already has a pad. Select it and use Replace pad.",
                self.note.midi()
            )),
            _ => Ok(pad),
        }
    }

    pub(crate) fn set(
        &self,
        patch: String,
        pitch: Option<Pitch>,
        label: Option<String>,
    ) -> Command {
        Command::KitPadSet {
            kit: self.kit.clone(),
            note: self.note,
            patch,
            pitch,
            label,
        }
    }
}

pub(super) fn edit(
    action: Action,
    project: &Project,
    track: &Track,
    cursor: usize,
) -> Option<Edit> {
    if track.kind() != TrackKind::Notes {
        return None;
    }
    match action {
        Action::New => return Some(name(track, None, false)),
        Action::Assign => return Some(Edit::Pick(track.id().into(), Mode::Kit)),
        _ => {}
    }
    let (kit, id) = project.resolve_kit(track.patch()?).ok()?;
    let reference = id.reference().into_owned();
    if matches!(action, Action::Copy) {
        return Some(name(track, Some(reference), false));
    }
    let pad = kit.pads().get(cursor);
    if matches!(action, Action::Preview) {
        return Some(pad.map_or_else(
            || Edit::Error("No pads to preview. Add a pad first.".into()),
            |pad| {
                Edit::Set(Command::KitAudition {
                    kit: reference.clone(),
                    pad: Some(pad.note),
                })
            },
        ));
    }
    if !matches!(action, Action::Add) && pad.is_none() {
        return Some(Edit::Error("No pad selected. Add a pad first.".into()));
    }
    if id.origin == CatalogOrigin::Factory {
        return Some(copy_before_edit(track, id));
    }
    if matches!(action, Action::Add) {
        return Some(
            Form::Add {
                track: track.id().into(),
                kit: reference,
            }
            .open(None),
        );
    }
    let pad = pad?;
    let slot = PadSlot::existing(track, id, pad);
    match action {
        Action::Replace => Some(Edit::Pick(track.id().into(), Mode::Pad(slot))),
        Action::Pitch => Some(Form::Pitch(slot).open(Some(pitch_name(pad.pitch.midi())))),
        Action::Label => Some(Form::Label(slot).open(Some(pad.label.clone()))),
        Action::Clear => Some(Edit::Set(Command::KitPadRemove {
            kit: slot.kit,
            note: slot.note,
        })),
        _ => None,
    }
}

fn name(track: &Track, from: Option<String>, before_edit: bool) -> Edit {
    Form::Name {
        track: track.id().into(),
        from,
        before_edit,
    }
    .open(None)
}

pub(super) fn copy_before_edit(track: &Track, id: CatalogId<'_>) -> Edit {
    name(track, Some(id.reference().into_owned()), true)
}

pub(super) fn toolbar(ui: &mut Ui, is_kit: bool, has_sound: bool) -> Option<Action> {
    ui.horizontal_wrapped(|ui| {
        ui.label(if is_kit { "Kit:" } else { "Sound:" });
        let new = button(ui, "New kit", "Shift+N");
        let assign = button(ui, "Assign kit", "Shift+K");
        let copy = is_kit && button(ui, "Copy kit", "C");
        let save = has_sound && button(ui, "Save to library", "Alt+S");
        [
            (new, Action::New),
            (assign, Action::Assign),
            (copy, Action::Copy),
            (save, Action::SaveToLibrary),
        ]
        .into_iter()
        .find_map(|(clicked, action)| clicked.then_some(action))
    })
    .inner
}

pub(super) fn draw(
    ui: &mut Ui,
    kit: &Kit,
    id: CatalogId<'_>,
    cursor: &mut usize,
    reveal: bool,
) -> (bool, Option<Action>) {
    super::heading(ui, format!("{} ({} kit)", id.name, id.origin.as_str()));
    if id.origin == CatalogOrigin::Factory {
        ui.label("Factory map · copy to edit");
    }
    ui.separator();
    super::heading(ui, "PADS · RECEIVE");
    if kit.pads().is_empty() {
        ui.label("No pads yet. Add one to map a key.");
    }
    let mut selected = false;
    for (index, pad) in kit.pads().iter().enumerate() {
        let row = format!(
            "{:>3}  {:<3}  {}",
            pad.note.midi(),
            pitch_name(pad.note.midi()),
            pad.label
        );
        let response = ui
            .add(Button::selectable(*cursor == index, &row).truncate())
            .on_hover_text(row);
        if *cursor == index && reveal {
            response.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
        }
        if response.clicked_by(PointerButton::Primary) {
            *cursor = index;
            selected = true;
        }
    }
    ui.separator();
    let pad = kit.pads().get(*cursor);
    if let Some(pad) = pad {
        ui.label(format!(
            "Play: {} ({})",
            pitch_name(pad.pitch.midi()),
            pad.pitch.midi()
        ));
    }
    let action = ui
        .horizontal_wrapped(|ui| {
            let mut action = button(ui, "Add pad", "Insert").then_some(Action::Add);
            if pad.is_some() {
                for (label, key, intent) in [
                    ("Preview", "P", Action::Preview),
                    ("Replace pad", "Enter", Action::Replace),
                    ("Play pitch", "R", Action::Pitch),
                    ("Label", "L", Action::Label),
                    ("Clear pad", "Delete", Action::Clear),
                ] {
                    if button(ui, label, key) {
                        action = Some(intent);
                    }
                }
            }
            action
        })
        .inner;
    (selected, action)
}

fn button(ui: &mut Ui, label: &str, key: &str) -> bool {
    ui.button(label)
        .on_hover_text(key)
        .clicked_by(PointerButton::Primary)
}
