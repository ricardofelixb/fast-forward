use egui::{Label, RichText, ScrollArea, Ui};
use ff_core::{Cable, Patch, factory_patches};

use crate::{Palette, piano_roll};

pub(crate) const WIDTH_CHARS: f32 = 46.0;

pub(crate) fn is_factory(patch: &Patch) -> bool {
    factory_patches().iter().any(|p| p.name() == patch.name())
}

pub(crate) fn draw(ui: &mut Ui, patch: Option<&Patch>, palette: &Palette, focused: bool) {
    ScrollArea::both().auto_shrink(false).show(ui, |ui| {
        let Some(patch) = patch else {
            ui.label("No track selected");
            return;
        };
        heading(
            ui,
            format!(
                "{}{}",
                patch.name(),
                if is_factory(patch) { " (factory)" } else { "" },
            ),
        );
        for block in patch.blocks() {
            let spec = block.kind().spec();
            heading(ui, format!("{} {}", block.id(), spec.name));
            for param in spec.params {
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
                ui.add(Label::new(format!("  {}: {value}{unit}", param.name)).extend());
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
