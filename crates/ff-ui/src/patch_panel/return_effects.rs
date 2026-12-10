use egui::{Context, ScrollArea, Ui};
use ff_core::{BlockKind, Command, Return, ReturnEffect};

use super::{
    Edit, Frame,
    effects::{ChainControls, plugin_choices},
    heading, plugin_details,
};
use crate::{
    Palette,
    plugin_catalog::Plugin,
    settings::{Dropdown, choice},
};

const ADD: &str = "Add effect…";

const BUILT_INS: [(BlockKind, &str); 4] = [
    (BlockKind::Drive, "Drive"),
    (BlockKind::Delay, "Delay"),
    (BlockKind::Reverb, "Reverb"),
    (BlockKind::Chorus, "Chorus"),
];

#[derive(Debug, Default)]
pub(crate) struct ReturnEffectsPanel {
    controls: ChainControls,
    focus_chain: bool,
    owner: Option<(u64, String)>,
    selected: Option<String>,
}

impl ReturnEffectsPanel {
    pub(crate) fn focus(&mut self) {
        self.focus_chain = true;
    }

    pub(crate) fn hide(&mut self, ctx: &Context) {
        self.controls.hide(ctx);
    }

    pub(crate) fn keyboard(&mut self, ctx: &Context) -> bool {
        self.controls.keyboard(ctx, false, || {})
    }

    pub(crate) fn select(&mut self, id: &str) {
        self.selected = Some(id.into());
    }

    pub(crate) fn draw(
        &mut self,
        ui: &mut Ui,
        ret: &Return,
        palette: &Palette,
        frame: &Frame<'_>,
    ) -> Option<Edit> {
        let owner = (frame.generation, ret.id());
        if self
            .owner
            .as_ref()
            .map(|(generation, id)| (*generation, id.as_str()))
            != Some(owner)
        {
            self.hide(ui.ctx());
            self.selected = None;
            self.owner = Some((owner.0, owner.1.into()));
        }
        self.controls.ids.clear();
        egui::Frame::new()
            .fill(palette.lighter_background)
            .inner_margin(6)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                heading(ui, "Return effects");
                ui.label(ret.name());
                ScrollArea::vertical()
                    .id_salt(("return effects", owner))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.push_id(owner, |ui| self.chain(ui, ret, frame)).inner
                    })
                    .inner
            })
            .inner
    }

    fn chain(&mut self, ui: &mut Ui, ret: &Return, frame: &Frame<'_>) -> Option<Edit> {
        let effects = ret.effects();
        let plugins = frame.plugins.effects(frame.handle);
        let focus = std::mem::take(&mut self.focus_chain);
        self.controls.engaged |= focus;
        if effects.is_empty() {
            ui.label("No effects");
            if focus {
                let trigger = Dropdown::trigger_id(ui, ADD);
                ui.memory_mut(|memory| memory.request_focus(trigger));
            }
        }
        let mut index = effects
            .iter()
            .position(|effect| Some(effect.id()) == self.selected.as_deref())
            .unwrap_or(0);
        self.selected = effects.get(index).map(|effect| effect.id().to_owned());
        for (i, effect) in effects.iter().enumerate() {
            let row = self.controls.row(
                ui,
                effect.id(),
                i,
                i == index,
                name(effect, plugins),
                effect.bypassed(),
            );
            if focus && i == index {
                row.request_focus();
            }
            if row.clicked() {
                index = i;
                self.select(effect.id());
                self.controls.dropdown.dismiss(ui.ctx());
            }
        }
        let edit = |command| Edit::ReturnEffect(command, frame.generation);
        let add = self
            .controls
            .pick(ui, ADD, ADD, |ui, opening| {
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
                edit(Command::ReturnEffectAdd {
                    ret: ret.id().into(),
                    kind: kind.into(),
                    id: None,
                    plugin,
                })
            });
        let Some(effect) = effects.get(index) else {
            return add;
        };
        ui.push_id(effect.id(), |ui| {
            ui.separator();
            let actions = ui
                .horizontal_wrapped(|ui| self.actions(ui, ret, effect, index))
                .inner;
            let editor = effect.clap().and_then(|sound| {
                let id = sound.clap_id();
                let name = Plugin::name_for(plugins, id);
                plugin_details(
                    ui,
                    name,
                    id,
                    "Run plugin list --kind effect to find installed effects. \
                     Remove this effect or bypass it.",
                );
                (name.is_some() && self.controls.button(ui, "Open editor")).then(|| {
                    Edit::OpenPlugin {
                        target: effect.id().into(),
                        generation: frame.generation,
                    }
                })
            });
            add.or_else(|| actions.map(edit)).or(editor)
        })
        .inner
    }

    fn actions(
        &mut self,
        ui: &mut Ui,
        ret: &Return,
        effect: &ReturnEffect,
        index: usize,
    ) -> Option<Command> {
        let position =
            self.controls
                .reorder(ui, index, ret.effects().len(), ["Move up", "Move down"]);
        let on = !effect.bypassed();
        let bypass = self
            .controls
            .button(ui, if on { "Bypass" } else { "Enable" });
        let remove = self.controls.button(ui, "Remove");
        position
            .map(|position| Command::ReturnEffectMove {
                ret: ret.id().into(),
                effect: effect.id().into(),
                position,
            })
            .or_else(|| {
                bypass.then(|| Command::ReturnEffectBypass {
                    ret: ret.id().into(),
                    effect: effect.id().into(),
                    on,
                })
            })
            .or_else(|| {
                remove.then(|| Command::ReturnEffectRemove {
                    ret: ret.id().into(),
                    block: effect.id().into(),
                })
            })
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
