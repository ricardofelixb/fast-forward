use egui::{Context, Ui};
use ff_core::{
    Block, BlockKind, BlockParamType, Command, LIMITER_GAIN, Master, Project, Return, ReturnEffect,
};

use super::{
    Edit, Frame,
    device_chain::{self, Card, Chain},
    effects::{ChainControls, PillEdit, changed, plugin_choices},
    heading,
    pill::{PillScale, PillState},
    plugin_details,
};
use crate::{
    Palette,
    plugin_catalog::Plugin,
    settings::{Dropdown, choice},
};

const ADD: &str = "Add effect…";

const BUILT_INS: [(BlockKind, &str); 6] = [
    (BlockKind::Eq, "EQ"),
    (BlockKind::Compressor, "Compressor"),
    (BlockKind::Drive, "Drive"),
    (BlockKind::Delay, "Delay"),
    (BlockKind::Reverb, "Reverb"),
    (BlockKind::Chorus, "Chorus"),
];

#[derive(Clone, Copy)]
pub(crate) enum Bus<'a> {
    Return(&'a Return),
    Master(&'a Master),
}

impl<'a> Bus<'a> {
    pub(crate) fn find(project: &'a Project, id: &str) -> Option<Self> {
        if id == "master" {
            Some(Self::Master(project.master()))
        } else {
            project
                .returns()
                .iter()
                .find(|ret| ret.id() == id)
                .map(|ret| Self::Return(ret))
        }
    }

    pub(crate) fn id(self) -> &'a str {
        match self {
            Self::Return(ret) => ret.id(),
            Self::Master(_) => "master",
        }
    }

    pub(crate) fn effects(self) -> &'a [ReturnEffect] {
        match self {
            Self::Return(ret) => ret.effects(),
            Self::Master(master) => master.effects(),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct ReturnEffectsPanel {
    controls: ChainControls,
    focus_chain: bool,
    stamp: Option<(u64, u64, String)>,
    reveal: Option<String>,
    pills: PillState,
}

impl ReturnEffectsPanel {
    pub(crate) fn focus(&mut self) {
        self.focus_chain = true;
    }

    pub(crate) fn hide(&mut self, ctx: &Context) {
        self.controls.hide(ctx);
        self.pills.cancel_drag();
    }

    pub(crate) fn keyboard(&mut self, ctx: &Context) -> bool {
        self.controls.keyboard(ctx, self.pills.active(), || {
            self.pills.cancel_drag();
        })
    }

    pub(crate) fn select(&mut self, id: &str) {
        self.reveal = Some(id.into());
    }

    pub(crate) fn draw(
        &mut self,
        ui: &mut Ui,
        bus: Bus<'_>,
        palette: &Palette,
        frame: &Frame<'_>,
    ) -> Option<Edit> {
        let owner = (frame.generation, bus.id());
        let stamp = (frame.generation, frame.status.revision, bus.id());
        let previous = self
            .stamp
            .as_ref()
            .map(|(generation, revision, id)| (*generation, *revision, id.as_str()));
        let changed = previous != Some(stamp);
        if previous.is_none_or(|(generation, _, id)| (generation, id) != owner) {
            self.hide(ui.ctx());
        }
        if changed || !ui.is_enabled() {
            self.pills.cancel_drag();
            self.stamp = Some((stamp.0, stamp.1, stamp.2.to_owned()));
        }
        self.controls.ids.clear();
        ui.horizontal(|ui| match bus {
            Bus::Return(ret) => {
                heading(ui, "Return effects");
                ui.weak(ret.name());
            }
            Bus::Master(_) => heading(ui, "Master effects"),
        });
        let result = Chain::show(ui, owner, palette, frame.meters, |ui, chain| {
            self.chain(ui, chain, bus, palette, frame)
        });
        self.pills.finish_if_released(ui);
        result
    }

    fn chain(
        &mut self,
        ui: &mut Ui,
        chain: Chain<'_>,
        bus: Bus<'_>,
        palette: &Palette,
        frame: &Frame<'_>,
    ) -> Option<Edit> {
        let effects = bus.effects();
        let plugins = frame.plugins.effects(frame.handle);
        let focus = std::mem::take(&mut self.focus_chain);
        let reveal = self.reveal.take();
        self.controls.engaged |= focus;
        let edit = |command| Edit::ReturnEffect(command, frame.generation);
        let mut result = None;
        chain.meter(ui, None);
        for (index, effect) in effects.iter().enumerate() {
            let title = name(effect, plugins);
            let compressor = matches!(effect, ReturnEffect::Native { block, .. } if block.kind() == BlockKind::Compressor);
            let (toggle, action, body) = chain.card(
                ui,
                Card {
                    id: effect.id(),
                    title,
                    width: 224.0,
                    bypassed: effect.bypassed(),
                    focus: (focus && index == 0) || reveal.as_deref() == Some(effect.id()),
                },
                self,
                |ui, panel, collapsed| {
                    panel.actions(ui, bus, effect, index, title, palette, collapsed)
                },
                |ui, panel| {
                    let reduction = compressor.then_some((effect.id(), !effect.bypassed(), title));
                    chain.effect_body(ui, reduction, |ui| {
                        panel.device(ui, bus, effect, palette, frame)
                    })
                },
            );
            self.controls.card_toggle(&toggle);
            if toggle.clicked() {
                self.controls.dropdown.dismiss(ui.ctx());
                self.pills.cancel_drag();
            }
            result = result
                .or_else(|| action.map(edit))
                .or_else(|| body.flatten());
            chain.meter(ui, Some((effect.id(), title)));
        }
        let add = chain.surface(ui, 126.0, |ui| {
            if effects.is_empty() {
                if focus {
                    let trigger = Dropdown::trigger_id(ui, ADD);
                    ui.memory_mut(|memory| memory.request_focus(trigger));
                }
                ui.label("No effects");
            }
            self.add(ui, bus, plugins).map(edit)
        });
        let limiter = if let Bus::Master(master) = bus {
            let edit = self.limiter(ui, chain, master, palette, frame.generation);
            chain.limiter_output(ui);
            edit
        } else {
            None
        };
        result.or(add).or(limiter)
    }

    fn add(&mut self, ui: &mut Ui, bus: Bus<'_>, plugins: &[Plugin]) -> Option<Command> {
        self.controls
            .pick(ui, ADD, "+ Add effect", |ui, opening| {
                let mut next = None;
                for (index, (kind, label)) in BUILT_INS.into_iter().enumerate() {
                    if choice(ui, false, label, opening && index == 0) {
                        next = Some((kind.spec().name, None));
                    }
                }
                ui.separator();
                heading(ui, "Plugins");
                plugin_choices(ui, plugins, false)
                    .map(|id| ("clap", Some(id.into())))
                    .or(next)
            })
            .map(|(kind, plugin)| {
                let kind = kind.into();
                match bus {
                    Bus::Return(ret) => Command::ReturnEffectAdd {
                        ret: ret.id().into(),
                        kind,
                        id: None,
                        plugin,
                    },
                    Bus::Master(_) => Command::MasterEffectAdd {
                        kind,
                        id: None,
                        plugin,
                    },
                }
            })
    }

    fn device(
        &mut self,
        ui: &mut Ui,
        bus: Bus<'_>,
        effect: &ReturnEffect,
        palette: &Palette,
        frame: &Frame<'_>,
    ) -> Option<Edit> {
        match effect {
            ReturnEffect::Native { block, .. } => {
                self.native(ui, bus, block, palette, frame.generation)
            }
            ReturnEffect::Clap { sound, .. } => {
                let id = sound.clap_id();
                let name = Plugin::name_for(frame.plugins.effects(frame.handle), id);
                plugin_details(
                    ui,
                    name,
                    id,
                    "Run plugin list --kind effect to find installed effects. Remove this effect or bypass it.",
                );
                (name.is_some() && self.controls.button(ui, "Open editor")).then(|| {
                    Edit::OpenPlugin {
                        target: effect.id().into(),
                        generation: frame.generation,
                    }
                })
            }
        }
    }

    fn native(
        &mut self,
        ui: &mut Ui,
        bus: Bus<'_>,
        block: &Block,
        palette: &Palette,
        generation: u64,
    ) -> Option<Edit> {
        let mut edit = None;
        for param in block.kind().spec().params {
            let (default, range, scale) = match param.ty {
                BlockParamType::Float { default, min, max } => {
                    let step = if max - min < 2.0 { 0.01 } else { 0.1 };
                    (default, min..=max, PillScale::linear(step, step * 0.1))
                }
                BlockParamType::Integer { default, min, max } => (
                    f64::from(default),
                    f64::from(min)..=f64::from(max),
                    PillScale::integer(4.0),
                ),
                _ => continue,
            };
            let parameter = format!("{}.{}", block.id(), param.name);
            let command = |value: f64| match bus {
                Bus::Return(ret) => Command::ReturnEffectSet {
                    ret: ret.id().into(),
                    parameter: parameter.clone(),
                    value: value.into(),
                },
                Bus::Master(_) => Command::MasterEffectSet {
                    parameter: parameter.clone(),
                    value: value.into(),
                },
            };
            let current = block
                .value(param.name)
                .and_then(|value| value.as_f64())
                .unwrap_or(default);
            let prefix = match bus {
                Bus::Return(ret) => format!("return effect set {} {parameter}", ret.id()),
                Bus::Master(_) => format!("master effect set {parameter}"),
            };
            let mut label = param.name.replace('_', " ");
            if let Some(first) = label.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            let change = self.controls.pill(
                ui,
                &mut self.pills,
                param.name,
                &label,
                current,
                range,
                param.unit,
                scale,
                palette,
                prefix,
                changed(current, default).map(command),
                generation,
            );
            edit = edit.or_else(|| pill_edit(change, generation, command));
        }
        edit
    }

    fn limiter(
        &mut self,
        ui: &mut Ui,
        chain: Chain<'_>,
        master: &Master,
        palette: &Palette,
        generation: u64,
    ) -> Option<Edit> {
        let (toggle, power, body) = chain.card(
            ui,
            Card {
                id: "limiter",
                title: "Master Limiter",
                width: 206.0,
                bypassed: !master.limiter,
                focus: false,
            },
            self,
            |ui, panel, _| {
                device_chain::power(
                    ui,
                    &mut panel.controls,
                    "Master Limiter",
                    master.limiter,
                    palette,
                )
            },
            |ui, panel| {
                ui.horizontal_top(|ui| {
                    chain.reduction(ui, None, master.limiter, "Master Limiter");
                    ui.vertical(|ui| {
                        let command = |value| Command::MasterLimiter {
                            on: None,
                            gain_db: Some(value),
                        };
                        let gain = panel.controls.pill(
                            ui,
                            &mut panel.pills,
                            "limiter gain",
                            "Gain",
                            master.limiter_gain_db,
                            LIMITER_GAIN,
                            "dB",
                            PillScale::linear(0.1, 0.01),
                            palette,
                            "master limiter --gain-db".into(),
                            changed(master.limiter_gain_db, 0.0).map(command),
                            generation,
                        );
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let label = ui.label("Ceiling");
                            let id = ui.make_persistent_id("limiter ceiling");
                            ui.add_enabled_ui(false, |ui| {
                                panel
                                    .pills
                                    .show(
                                        ui,
                                        id,
                                        Some(label.id),
                                        -1.0,
                                        -1.0..=-1.0,
                                        PillScale::linear(0.1, 0.01),
                                        84.0,
                                        palette,
                                        |_| "-1 dBFS".into(),
                                    )
                                    .0
                            })
                            .inner
                            .on_disabled_hover_text("Fixed limiter ceiling");
                        });
                        pill_edit(gain, generation, command)
                    })
                    .inner
                })
                .inner
            },
        );
        self.controls.card_toggle(&toggle);
        if toggle.clicked() {
            self.pills.cancel_drag();
        }
        power
            .then_some({
                Edit::ReturnEffect(
                    Command::MasterLimiter {
                        on: Some(!master.limiter),
                        gain_db: None,
                    },
                    generation,
                )
            })
            .or_else(|| body.flatten())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "bus actions need the displayed title and position of the effect"
    )]
    fn actions(
        &mut self,
        ui: &mut Ui,
        bus: Bus<'_>,
        effect: &ReturnEffect,
        index: usize,
        title: &str,
        palette: &Palette,
        collapsed: bool,
    ) -> Option<Command> {
        let on = !effect.bypassed();
        let id = || effect.id().to_owned();
        let bypass =
            device_chain::power(ui, &mut self.controls, title, on, palette).then(|| match bus {
                Bus::Return(ret) => Command::ReturnEffectBypass {
                    ret: ret.id().into(),
                    effect: id(),
                    on,
                },
                Bus::Master(_) => Command::MasterEffectBypass { effect: id(), on },
            });
        if collapsed {
            return bypass;
        }
        let position = self.controls.reorder(
            ui,
            index,
            bus.effects().len(),
            [
                &format!("Move {title} earlier"),
                &format!("Move {title} later"),
            ],
        );
        let remove = device_chain::remove(ui, &mut self.controls, &format!("Remove {title}"));
        if let Some(position) = position {
            Some(match bus {
                Bus::Return(ret) => Command::ReturnEffectMove {
                    ret: ret.id().into(),
                    effect: id(),
                    position,
                },
                Bus::Master(_) => Command::MasterEffectMove {
                    effect: id(),
                    position,
                },
            })
        } else if remove {
            Some(match bus {
                Bus::Return(ret) => Command::ReturnEffectRemove {
                    ret: ret.id().into(),
                    block: id(),
                },
                Bus::Master(_) => Command::MasterEffectRemove { block: id() },
            })
        } else {
            bypass
        }
    }
}

fn pill_edit(
    change: PillEdit,
    generation: u64,
    command: impl FnOnce(f64) -> Command,
) -> Option<Edit> {
    match change {
        PillEdit::None => None,
        PillEdit::Value(value) => Some(Edit::ReturnEffect(command(value), generation)),
        PillEdit::Prompt(edit) => Some(*edit),
    }
}

fn name<'a>(effect: &'a ReturnEffect, plugins: &'a [Plugin]) -> &'a str {
    match effect {
        ReturnEffect::Native { block, .. } => BUILT_INS
            .into_iter()
            .find_map(|(kind, label)| (kind == block.kind()).then_some(label))
            .unwrap_or_else(|| block.kind().spec().name),
        ReturnEffect::Clap { sound, .. } => {
            let id = sound.clap_id();
            Plugin::name_for(plugins, id).unwrap_or(id)
        }
    }
}
