use egui::{Label, RichText, ScrollArea, Ui, style::ScrollAnimation};
use ff_core::{
    Block, BlockParam, BlockParamType, Cable, Command, Patch, Project, Sound, SoundOrigin, Track,
};
use ff_engine::Request;
use serde_json::Value;

use crate::{Palette, keys::PatchAction, piano_roll};

pub(crate) const WIDTH_CHARS: f32 = 46.0;
const BLOCK_SET: &str = "block set";
pub(crate) const COMMANDS: &[&str] = &[BLOCK_SET, "batch", "patch new", "track patch"];

#[derive(Debug, Default)]
pub(crate) struct PatchPanel {
    pub(crate) visible: bool,
    pub(crate) pending: Option<FactoryEdit>,
    track: Option<String>,
    cursor: usize,
    reveal: bool,
}

pub(crate) enum Edit {
    Set(Command),
    Prompt(String),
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

    fn sync(&mut self, track: Option<&Track>, patch: Option<&Patch>) {
        if self.track.as_deref() != track.map(Track::id) {
            self.track = track.map(|t| t.id().to_owned());
            self.cursor = 0;
            self.reveal_cursor();
        }
        let last = patch.map_or(0, |p| parameters(p).count().saturating_sub(1));
        if self.cursor > last {
            self.cursor = last;
            self.reveal_cursor();
        }
    }

    pub(crate) fn key(
        &mut self,
        action: PatchAction,
        delta: i8,
        project: &Project,
        track: &Track,
    ) -> Option<Edit> {
        let item = project.resolve_sound(track.patch()).ok()?;
        let Sound::Patch(patch) = item.sound else {
            return None;
        };
        self.sync(Some(track), Some(patch));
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
                project.sound_reference(item)
            )));
        };
        let value = step(param, &block.value(param.name)?, delta, large)?;
        if item.origin == SoundOrigin::Factory {
            let copy = (1..=project.sounds().count() + 1)
                .map(|n| format!("{}-{n}", patch.name()))
                .find(|name| !project.sounds().any(|item| item.sound.name() == name))?;
            self.pending = Some(FactoryEdit {
                source: project.sound_reference(item).into_owned(),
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
    ) {
        let sound = track.and_then(|track| project.resolve_sound(track.patch()).ok());
        self.sync(
            track,
            sound.and_then(|item| match item.sound {
                Sound::Patch(patch) => Some(patch),
                Sound::Kit(_) => None,
            }),
        );
        ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            let Some(item) = sound else {
                ui.label("No track selected");
                return;
            };
            let origin = if item.origin == SoundOrigin::Factory {
                " (factory)"
            } else {
                ""
            };
            let Sound::Patch(patch) = item.sound else {
                heading(ui, format!("{} (kit){origin}", item.sound.name()));
                return;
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
