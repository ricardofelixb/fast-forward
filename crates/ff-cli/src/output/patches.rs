use std::io::{self, Write};

use anyhow::Result;
use ff_core::{BlockParam, NOTE_VELOCITY, Pad, Patch, VOICE_OUTPUT, block_catalog};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{rows, write_json};

pub(crate) fn blocks(json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    let catalog = block_catalog();
    if json {
        let blocks = catalog.iter().map(|spec| json!({
            "kind": spec.kind, "scope": spec.scope, "inputs": spec.inputs, "outputs": spec.outputs,
            "params": spec.params.iter().map(parameter).collect::<Vec<_>>(),
        })).collect::<Vec<_>>();
        return write_json(
            out,
            &json!({"blocks": blocks, "endpoints": {"source": NOTE_VELOCITY, "sink": VOICE_OUTPUT}}),
        );
    }
    writeln!(
        out,
        "Built-in source: {NOTE_VELOCITY}; sink: {VOICE_OUTPUT}"
    )?;
    for spec in catalog {
        let inputs = if spec.inputs.is_empty() {
            "none".into()
        } else {
            spec.inputs.join(", ")
        };
        writeln!(
            out,
            "{} ({}): inputs {inputs}; outputs {}",
            spec.name,
            spec.scope,
            spec.outputs.join(", ")
        )?;
        for param in spec.params {
            let meta = parameter(param);
            write!(out, "  {}", param.name)?;
            if let Some(value) = param.ty.default_value() {
                write!(out, ": {}", setting(&value, param.unit))?;
            }
            if let Some(words) = meta["values"].as_array() {
                let words = words.iter().filter_map(Value::as_str).collect::<Vec<_>>();
                write!(out, " [{}]", words.join(", "))?;
            } else if let (Some(min), Some(max)) = (meta["min"].as_f64(), meta["max"].as_f64()) {
                write!(out, " [{min}..{max}]")?;
            }
            if let Some(modulation) = param.modulation {
                let unit = if modulation.unit.is_empty() {
                    "unitless"
                } else {
                    modulation.unit
                };
                write!(out, "; modulation: {unit}")?;
            }
            writeln!(out)?;
        }
    }
    Ok(())
}

fn parameter(param: &BlockParam) -> Value {
    let ty = json!(param.ty);
    json!({"name": param.name, "type": ty["type"], "default": ty["default"], "min": ty["min"],
        "max": ty["max"], "unit": param.unit, "values": ty["values"], "modulation": param.modulation})
}

pub(crate) fn list(data: Value) -> Result<()> {
    #[derive(Deserialize)]
    struct KitUse {
        kit: String,
        note: u8,
    }
    #[derive(Deserialize)]
    struct PatchRow {
        id: String,
        origin: String,
        kind: String,
        tracks: Vec<String>,
        kits: Vec<KitUse>,
    }
    let patches: Vec<PatchRow> = serde_json::from_value(data)?;
    let mut out = io::stdout().lock();
    if patches.is_empty() {
        writeln!(out, "No matching sounds.")?;
        return Ok(());
    }
    rows(
        out,
        patches.into_iter().map(|patch| {
            let mut users = patch.tracks;
            users.extend(
                patch
                    .kits
                    .into_iter()
                    .map(|pad| format!("{} pad {}", pad.kit, pad.note)),
            );
            [
                patch.id,
                patch.origin,
                patch.kind,
                if users.is_empty() {
                    "unused".into()
                } else {
                    users.join(", ")
                },
            ]
        }),
    )
}

#[derive(Deserialize)]
struct KitRow {
    reference: String,
    origin: String,
    tracks: Vec<String>,
    pads: Vec<Pad>,
}

pub(crate) fn kits(data: Value, list: bool) -> Result<()> {
    let kits: Vec<KitRow> = if list {
        serde_json::from_value(data)?
    } else {
        vec![serde_json::from_value(data)?]
    };
    let mut out = io::stdout().lock();
    if kits.is_empty() {
        writeln!(out, "No kits. Create one with fast-forward kit new NAME.")?;
    }
    for kit in kits {
        let tracks = if kit.tracks.is_empty() {
            "unused".into()
        } else {
            kit.tracks.join(", ")
        };
        writeln!(out, "{} ({}): {tracks}", kit.reference, kit.origin)?;
        if kit.pads.is_empty() {
            writeln!(out, "  No pads.")?;
        }
        for pad in kit.pads {
            writeln!(
                out,
                "  {}  {:?} → {} at MIDI {}",
                pad.note.midi(),
                pad.label,
                pad.patch,
                pad.pitch.midi()
            )?;
        }
    }
    Ok(())
}

pub(crate) fn show(mut data: Value, json: bool) -> Result<()> {
    let reference = data["reference"].take();
    let origin = data["origin"].take();
    let patch: Patch = serde_json::from_value(data)?;
    let mut out = io::stdout().lock();
    if json {
        let blocks = patch
            .blocks()
            .iter()
            .map(|block| {
                let params = block
                    .kind()
                    .spec()
                    .params
                    .iter()
                    .filter_map(|param| {
                        Some((
                            param.name.to_owned(),
                            json!({"value": block.value(param.name)?, "unit": param.unit}),
                        ))
                    })
                    .collect::<Map<_, _>>();
                json!({"id": block.id(), "kind": block.kind(), "params": params})
            })
            .collect::<Vec<_>>();
        let mut row = json!({"name": patch.name(), "blocks": blocks, "cables": patch.cables()});
        if !reference.is_null() {
            row["reference"] = reference;
            row["origin"] = origin;
        }
        return write_json(out, &row);
    }
    writeln!(
        out,
        "{}",
        reference.as_str().unwrap_or_else(|| patch.name())
    )?;
    for block in patch.blocks() {
        let spec = block.kind().spec();
        writeln!(out, "{} ({})", block.id(), spec.name)?;
        for param in spec.params {
            if let Some(value) = block.value(param.name) {
                writeln!(out, "  {}: {}", param.name, setting(&value, param.unit))?;
            }
        }
    }
    for cable in patch.cables() {
        write!(out, "{} → {}", cable.from, cable.to)?;
        if let Some(amount) = cable.amount {
            write!(out, " × {amount}")?;
        }
        writeln!(out)?;
    }
    if !patch.reaches_output() {
        writeln!(out, "Warning: nothing reaches {VOICE_OUTPUT}.")?;
    }
    Ok(())
}

fn setting(value: &Value, unit: &str) -> String {
    let value = value.as_str().map_or_else(
        || {
            value
                .as_f64()
                .map_or_else(|| value.to_string(), |n| n.to_string())
        },
        |text| {
            if text.is_empty() {
                "\"\"".into()
            } else {
                text.to_owned()
            }
        },
    );
    if unit.is_empty() {
        value
    } else {
        format!("{value} {unit}")
    }
}
