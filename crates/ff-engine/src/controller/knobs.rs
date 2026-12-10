use ff_core::{BlockKind, BlockParam, BlockParamType, Patch};
use ff_kontrol::screen::KnobLabel;
use serde_json::Value;

mod clap;
mod controls;

pub(super) use controls::KnobControls;

const SLOTS: usize = 8;
const CURATED: [(BlockKind, &str); SLOTS] = [
    (BlockKind::Filter, "cutoff"),
    (BlockKind::Filter, "resonance"),
    (BlockKind::Env, "attack"),
    (BlockKind::Env, "decay"),
    (BlockKind::Env, "sustain"),
    (BlockKind::Env, "release"),
    (BlockKind::Lfo, "rate"),
    (BlockKind::Amp, "gain"),
];

/// The controller's eight-knob pages for a snapshot of a built-in patch.
#[derive(Debug)]
pub struct KnobMap(Vec<Knob>);

impl KnobMap {
    /// Puts the curated controls first, filling gaps and later pages in block order.
    pub fn new(patch: &Patch) -> Self {
        let mut curated: [Option<Knob>; SLOTS] = std::array::from_fn(|_| None);
        let mut rest = Vec::new();
        for (index, block) in patch.blocks().iter().enumerate() {
            let kind = block.kind();
            let number = 1 + patch.blocks()[..index]
                .iter()
                .filter(|other| other.kind() == kind)
                .count();
            for param in kind.spec().params {
                if matches!(
                    param.ty,
                    BlockParamType::Sample { .. } | BlockParamType::Modulation
                ) {
                    continue;
                }
                let Some(value) = block.value(param.name) else {
                    continue;
                };
                let knob = Knob {
                    parameter: format!("{}.{}", block.id(), param.name),
                    name: short_name(kind, param.name, number),
                    param,
                    value,
                };
                if number == 1
                    && let Some(slot) = CURATED.iter().position(|&key| key == (kind, param.name))
                {
                    curated[slot] = Some(knob);
                } else {
                    rest.push(knob);
                }
            }
        }
        let mut rest = rest.into_iter();
        let mut knobs: Vec<_> = curated
            .into_iter()
            .filter_map(|knob| knob.or_else(|| rest.next()))
            .collect();
        knobs.extend(rest);
        Self(knobs)
    }

    /// Number of pages, with one empty page for a patch without controls.
    pub fn pages(&self) -> usize {
        self.0.len().div_ceil(SLOTS).max(1)
    }

    /// Controls on the zero-based page, or an empty slice if it is out of range.
    pub fn page(&self, index: usize) -> &[Knob] {
        self.0.chunks(SLOTS).nth(index).unwrap_or_default()
    }
}

/// A patch parameter and its current value under one controller knob.
#[derive(Debug)]
pub struct Knob {
    parameter: String,
    name: String,
    param: &'static BlockParam,
    value: Value,
}

impl Knob {
    /// Parameter address accepted by `block set`.
    pub fn parameter(&self) -> &str {
        &self.parameter
    }

    /// Value after relative detents, clamped to the catalog range.
    pub fn stepped(&self, steps: i32) -> Option<Value> {
        match self.param.ty {
            BlockParamType::Float { min, max, .. } => {
                let value = self.value.as_f64()?;
                let step = f64::from(steps) / 100.0;
                let next = if self.logarithmic() {
                    value * (max / min).powf(step)
                } else {
                    value + (max - min) * step
                };
                Some(Value::from(next.clamp(min, max)))
            }
            BlockParamType::Integer { min, max, .. } => {
                let value = i32::try_from(self.value.as_i64()?).ok()?;
                Some(Value::from(value.saturating_add(steps).clamp(min, max)))
            }
            BlockParamType::Choice { values, .. } => {
                let index = self.choice_index(values)?;
                let next = index.saturating_add_signed(isize::try_from(steps).ok()?);
                Some(Value::from(values[next.min(values.len() - 1)]))
            }
            _ => None,
        }
    }

    /// Text and normalized bar for the knob's current value.
    pub fn label(&self) -> KnobLabel {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the screen needs only pixel precision"
        )]
        let fraction = self
            .fraction()
            .map(|fraction| fraction.clamp(0.0, 1.0) as f32);
        KnobLabel {
            name: self.name.clone(),
            value: self.value_text(),
            fraction,
        }
    }

    fn logarithmic(&self) -> bool {
        matches!(self.param.unit, "Hz" | "s")
    }

    fn choice_index(&self, values: &[&str]) -> Option<usize> {
        let value = self.value.as_str()?;
        values.iter().position(|&choice| choice == value)
    }

    fn fraction(&self) -> Option<f64> {
        match self.param.ty {
            BlockParamType::Float { min, max, .. } if self.logarithmic() => {
                Some((self.value.as_f64()? / min).ln() / (max / min).ln())
            }
            BlockParamType::Float { min, max, .. } => {
                Some((self.value.as_f64()? - min) / (max - min))
            }
            BlockParamType::Integer { min, max, .. } => {
                Some((self.value.as_f64()? - f64::from(min)) / f64::from(max - min))
            }
            BlockParamType::Choice { values, .. } => {
                let index = u32::try_from(self.choice_index(values)?).ok()?;
                let last = u32::try_from(values.len().saturating_sub(1).max(1)).ok()?;
                Some(f64::from(index) / f64::from(last))
            }
            _ => None,
        }
    }

    fn value_text(&self) -> String {
        let BlockParamType::Float { .. } = self.param.ty else {
            return self
                .value
                .as_str()
                .map_or_else(|| self.value.to_string(), str::to_owned);
        };
        let value = self
            .value
            .as_f64()
            .expect("a validated float parameter is numeric");
        match self.param.unit {
            "Hz" if value >= 1000.0 => format!("{:.1}k", value / 1000.0),
            "Hz" if value < 1.0 => format!("{value:.2}Hz"),
            "Hz" => format!("{value:.0}Hz"),
            "s" if value < 1.0 => format!("{:.0}ms", value * 1000.0),
            "s" => format!("{value:.1}s"),
            unit => format!("{value:.2}{unit}"),
        }
    }
}

fn short_name(kind: BlockKind, param: &str, number: usize) -> String {
    // Distinguish parameters with the same name on different block kinds.
    let mut label = match (kind, param) {
        (_, "resonance") => "Reso".into(),
        (BlockKind::Noise, "level") => "NoiseLvl".into(),
        (BlockKind::Sampler, "mode") => "PlayMode".into(),
        (BlockKind::Delay, "spread") => "DlySprd".into(),
        (BlockKind::Chorus, "rate") => "ChoRate".into(),
        (BlockKind::Drive, "mix") => "DrvMix".into(),
        (BlockKind::Delay, "mix") => "DlyMix".into(),
        (BlockKind::Reverb, "mix") => "RevMix".into(),
        (BlockKind::Chorus, "mix") => "ChoMix".into(),
        _ => {
            let mut name = param.to_owned();
            if let Some(initial) = name.get_mut(..1) {
                initial.make_ascii_uppercase();
            }
            name
        }
    };
    let suffix = if number == 1 {
        String::new()
    } else {
        number.to_string()
    };
    label.truncate(8 - suffix.len());
    label.push_str(&suffix);
    label
}
