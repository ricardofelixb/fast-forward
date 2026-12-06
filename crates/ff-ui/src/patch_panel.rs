use egui::{Label, RichText, ScrollArea, Ui, style::ScrollAnimation};
use ff_core::{
    Block, BlockParam, BlockParamType, Cable, CatalogEntry, CatalogOrigin, CatalogPayload, Command,
    Kit, Patch, Project, Track, TrackKind,
};
use ff_engine::Request;
use serde_json::Value;

use crate::{Palette, keys::PatchAction, patch_picker::Mode, piano_roll};

pub(crate) mod kit;

pub(crate) const WIDTH_CHARS: f32 = 46.0;
const BLOCK_SET: &str = "block set";
pub(crate) const COMMANDS: &[&str] = &[BLOCK_SET, "batch", "patch new", "track patch"];

#[derive(Debug, Default)]
pub(crate) struct PatchPanel {
    pub(crate) visible: bool,
    pub(crate) pending: Option<FactoryEdit>,
    track: Option<String>,
    cursor: usize,
    kit_reference: Option<String>,
    reveal: bool,
}

pub(crate) enum Edit {
    Set(Command),
    Prompt(String),
    Form(kit::Form, Option<String>),
    Pick(String, Mode),
    Batch(Request, Option<&'static str>),
    Error(String),
}

#[derive(Debug)]
pub(crate) struct FactoryEdit {
    source: String,
    copy: String,
    track: String,
    parameter: String,
    value: Value,
}

impl FactoryEdit {
    pub(crate) fn question(&self) -> String {
        format!(
            "{} is a factory patch: y copies it to {} and edits the copy, Esc cancels",
            self.source, self.copy,
        )
    }

    pub(crate) fn batch(self) -> Request {
        let commands = [
            Command::PatchNew {
                name: self.copy.clone(),
                from: Some(self.source),
            },
            Command::TrackPatch {
                track: self.track,
                patch: self.copy.clone(),
            },
            Command::BlockSet {
                patch: self.copy,
                parameter: self.parameter,
                value: self.value,
            },
        ];
        Request::Batch((1..).zip(commands).collect())
    }
}

impl PatchPanel {
    pub(crate) fn reveal_cursor(&mut self) {
        self.reveal = true;
    }

    fn sync(&mut self, track: Option<&Track>, sound: Option<CatalogEntry<'_>>) {
        let kit_reference = sound
            .filter(|item| matches!(item.payload, CatalogPayload::Kit(_)))
            .map(|item| item.id.reference());
        if self.track.as_deref() != track.map(Track::id)
            || self.kit_reference.as_deref() != kit_reference.as_deref()
        {
            self.track = track.map(|t| t.id().to_owned());
            self.kit_reference = kit_reference.map(std::borrow::Cow::into_owned);
            self.cursor = 0;
            self.reveal_cursor();
        }
        let count = match sound.map(|item| item.payload) {
            Some(CatalogPayload::Patch(patch)) => parameters(patch).count(),
            Some(CatalogPayload::Kit(kit)) => kit.pads().len(),
            _ => 0,
        };
        let last = count.saturating_sub(1);
        if self.cursor > last {
            self.cursor = last;
            self.reveal_cursor();
        }
    }

    pub(crate) fn kit_key(
        &mut self,
        action: kit::Action,
        project: &Project,
        track: &Track,
        kit: Option<&Kit>,
    ) -> Option<Edit> {
        self.sync(Some(track), project.resolve_sound(track.patch()).ok());
        if let kit::Action::Move(delta) = action {
            let last = kit?.pads().len().saturating_sub(1);
            self.cursor = self
                .cursor
                .saturating_add_signed(isize::from(delta))
                .min(last);
            self.reveal_cursor();
            return None;
        }
        kit::edit(action, project, track, self.cursor)
    }

    pub(crate) fn key(
        &mut self,
        action: PatchAction,
        delta: i8,
        project: &Project,
        track: &Track,
    ) -> Option<Edit> {
        let item = project.resolve_sound(track.patch()).ok()?;
        let patch = item.patch()?;
        self.sync(Some(track), Some(item));
        self.reveal_cursor();
        if matches!(action, PatchAction::Row) {
            self.cursor = self
                .cursor
                .saturating_add_signed(isize::from(delta))
                .min(parameters(patch).count().saturating_sub(1));
            return None;
        }
        let (block, param) = parameters(patch).nth(self.cursor)?;
        let parameter = format!("{}.{}", block.id(), param.name);
        let PatchAction::Step(large) = action else {
            return Some(Edit::Prompt(format!(
                "{BLOCK_SET} {} {parameter}",
                project.sound_reference(item.id)
            )));
        };
        let value = step(param, &block.value(param.name)?, delta, large)?;
        if item.id.origin == CatalogOrigin::Factory {
            let copy = (1..=project.catalog().count() + 1)
                .map(|n| format!("{}-{n}", patch.name()))
                .find(|name| !project.catalog().any(|entry| entry.id.name == name))?;
            self.pending = Some(FactoryEdit {
                source: project.sound_reference(item.id).into_owned(),
                copy,
                track: track.id().into(),
                parameter,
                value,
            });
            None
        } else {
            Some(Edit::Set(Command::BlockSet {
                patch: patch.name().into(),
                parameter,
                value,
            }))
        }
    }

    pub(crate) fn draw(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        track: Option<&Track>,
        palette: &Palette,
        focused: bool,
    ) -> (bool, Option<Edit>) {
        let sound = track.and_then(|track| project.resolve_sound(track.patch()).ok());
        self.sync(track, sound);
        let is_kit = self.kit_reference.is_some();
        let mut action = track
            .filter(|track| track.kind() == TrackKind::Notes)
            .and_then(|_| kit::toolbar(ui, is_kit));
        let mut selected_pad = false;
        let axes = if is_kit {
            ScrollArea::vertical()
        } else {
            ScrollArea::both()
        };
        axes.auto_shrink(false).show(ui, |ui| {
            let Some(item) = sound else {
                ui.label("No track selected");
                return;
            };
            if let CatalogPayload::Kit(kit) = item.payload {
                let (selected, pad_action) = kit::draw(
                    ui,
                    project,
                    kit,
                    item.id,
                    &mut self.cursor,
                    &mut self.reveal,
                );
                selected_pad = selected;
                action = action.or(pad_action);
                return;
            }
            let Some(patch) = item.patch() else {
                return;
            };
            let origin = if item.id.origin == CatalogOrigin::Factory {
                " (factory)"
            } else {
                ""
            };
            heading(ui, format!("{}{origin}", patch.name()));
            let mut index = 0;
            for block in patch.blocks() {
                let spec = block.kind().spec();
                heading(ui, format!("{} {}", block.id(), spec.name));
                for param in spec.params {
                    let editable = editable(param);
                    let selected = focused && editable && index == self.cursor;
                    index += usize::from(editable);
                    let marker = if selected { "> " } else { "  " };
                    let value = block.value(param.name).map_or_else(
                        || "modulation only".into(),
                        |value| {
                            value.as_str().map_or_else(
                                || {
                                    value
                                        .as_f64()
                                        .map_or_else(|| value.to_string(), |n| n.to_string())
                                },
                                str::to_owned,
                            )
                        },
                    );
                    let unit = unit_suffix(param.unit);
                    let mut text = RichText::new(format!("{marker}{}: {value}{unit}", param.name));
                    if selected {
                        text = text.color(palette.accent());
                    }
                    let row = ui.add(Label::new(text).extend());
                    if selected && std::mem::take(&mut self.reveal) {
                        row.scroll_to_me_animation(None, ScrollAnimation::none());
                    }
                }
            }
            heading(ui, "CABLES");
            for cable in patch.cables() {
                ui.add(Label::new(cable_text(patch, cable)).extend());
            }
        });
        if focused {
            piano_roll::outline(ui, ui.max_rect(), palette);
        }
        let edit = action
            .zip(track)
            .and_then(|(action, track)| kit::edit(action, project, track, self.cursor));
        (selected_pad, edit)
    }
}

fn parameters(patch: &Patch) -> impl Iterator<Item = (&Block, &BlockParam)> {
    patch.blocks().iter().flat_map(|block| {
        block
            .kind()
            .spec()
            .params
            .iter()
            .filter(|param| editable(param))
            .map(move |param| (block, param))
    })
}

fn editable(param: &BlockParam) -> bool {
    !matches!(
        param.ty,
        BlockParamType::Modulation | BlockParamType::Sample { .. }
    )
}

fn step(param: &BlockParam, value: &Value, delta: i8, large: bool) -> Option<Value> {
    match param.ty {
        BlockParamType::Float { min, max, .. } => {
            let current = value.as_f64()?;
            let amount = if matches!(param.unit, "Hz" | "s") {
                current * if large { 0.25 } else { 0.05 }
            } else {
                (max - min) * if large { 0.1 } else { 0.01 }
            };
            let next = current + f64::from(delta) * amount;
            // Round to six significant digits before the value reaches the session.
            let next = format!("{next:.5e}").parse::<f64>().ok()?.clamp(min, max);
            ((next - current).abs() > 0.0).then(|| Value::from(next))
        }
        BlockParamType::Integer { min, max, .. } => {
            let (min, max) = (i64::from(min), i64::from(max));
            let current = value.as_i64()?;
            let amount = if large && max - min > 24 { 12 } else { 1 };
            let next = (current + i64::from(delta) * amount).clamp(min, max);
            (next != current).then(|| Value::from(next))
        }
        BlockParamType::Choice { values, .. } => {
            let current = value.as_str()?;
            let index = values.iter().position(|&name| name == current)?;
            values
                .get(index.checked_add_signed(isize::from(delta))?)
                .map(|&name| Value::from(name))
        }
        BlockParamType::Modulation | BlockParamType::Sample { .. } => None,
    }
}

fn heading(ui: &mut Ui, text: impl Into<RichText>) {
    ui.add(Label::new(text.into().strong()).extend());
}

fn unit_suffix(unit: &str) -> String {
    if unit.is_empty() {
        String::new()
    } else {
        format!(" {unit}")
    }
}

fn cable_text(patch: &Patch, cable: &Cable) -> String {
    let amount = cable.amount.map_or_else(String::new, |amount| {
        let unit = cable
            .to
            .split_once('.')
            .and_then(|(id, name)| {
                let block = patch.blocks().iter().find(|block| block.id() == id)?;
                let param = block.kind().spec().params.iter().find(|p| p.name == name)?;
                Some(param.modulation?.unit)
            })
            .unwrap_or_default();
        format!(" × {amount}{}", unit_suffix(unit))
    });
    format!("{} → {}{amount}", cable.from, cable.to)
}
