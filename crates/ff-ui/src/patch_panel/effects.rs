//! Track insert cards and editing controls shared with the bus device chains.
mod eq;
mod spectrum;

use std::ops::RangeInclusive;

use egui::{Context, Id, Key, Response, RichText, ScrollArea, Ui};
use ff_core::{
    Command, CommandSpec, CompressorSettings, DetectorSource, Insert, InsertEffect, InsertKind,
    ParamType, Project, Track,
};

use crate::{
    Palette,
    patch_panel::{
        Edit, Frame,
        device_chain::{self, Card, Chain},
        graphs::Drag,
        pill::{PillOutcome, PillReset, PillScale, PillState},
        plugin_details,
    },
    plugin_catalog::Plugin,
    settings::{Dropdown, choice},
    theme::show_focus,
};

#[derive(Debug, Default)]
pub(crate) struct EffectsPanel {
    focus_chain: bool,
    reveal: Option<String>,
    controls: ChainControls,
    stamp: Option<(u64, u64, String)>,
    band: usize,
    graph_drag: Option<Drag>,
    pills: PillState,
    spectrum: spectrum::Spectrum,
}

impl EffectsPanel {
    pub(crate) fn focus(&mut self) {
        self.focus_chain = true;
        self.controls.engaged = true;
    }

    pub(crate) fn select(&mut self, id: &str) {
        self.reveal = Some(id.to_owned());
        self.cancel_gesture();
    }

    pub(crate) fn hide(&mut self, ctx: &Context, handle: &ff_engine::SessionHandle) {
        self.clear_watch(handle);
        self.controls.hide(ctx);
    }

    pub(crate) fn clear_watch(&mut self, handle: &ff_engine::SessionHandle) {
        self.spectrum.hide(handle);
        self.cancel_gesture();
    }

    pub(crate) fn keyboard(&mut self, ctx: &Context) -> bool {
        let graph = &mut self.graph_drag;
        let pills = &mut self.pills;
        self.controls
            .keyboard(ctx, graph.is_some() || pills.active(), || {
                *graph = None;
                pills.cancel_drag();
            })
    }

    fn cancel_gesture(&mut self) -> bool {
        let graph = self.graph_drag.take();
        self.pills.cancel_drag() || graph.is_some()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "track chain needs the device strip, track, project, and current frame"
    )]
    pub(crate) fn draw(
        &mut self,
        ui: &mut Ui,
        chain: Chain<'_>,
        project: &Project,
        track: &Track,
        palette: &Palette,
        frame: &Frame<'_>,
    ) -> Option<Edit> {
        let stamp = (frame.generation, frame.status.revision, track.id());
        let previous = self
            .stamp
            .as_ref()
            .map(|(generation, revision, id)| (*generation, *revision, id.as_str()));
        if previous.is_none_or(|(generation, _, id)| (generation, id) != (stamp.0, stamp.2)) {
            self.controls.dropdown.dismiss(ui.ctx());
        }
        if previous != Some(stamp) || !ui.is_enabled() {
            self.stamp = Some((stamp.0, stamp.1, stamp.2.to_owned()));
            self.cancel_gesture();
        }
        self.controls.ids.clear();
        let inserts = track.inserts();
        let plugins = frame.plugins.effects(frame.handle);
        let focus = std::mem::take(&mut self.focus_chain);
        let reveal = self.reveal.take();
        let eq = inserts.iter().find(|insert| {
            matches!(insert.effect(), InsertEffect::Eq { .. })
                && !device_chain::collapsed(ui, insert.id())
        });
        self.spectrum
            .update(ui.ctx(), project, track.id(), eq, frame);
        let mut edit = None;
        for (index, insert) in inserts.iter().enumerate() {
            let title = match insert.effect() {
                InsertEffect::Eq { .. } => "EQ",
                InsertEffect::Compressor { .. } => "Compressor",
                InsertEffect::Clap(sound) => {
                    let id = sound.clap_id();
                    Plugin::name_for(plugins, id).unwrap_or(id)
                }
            };
            let compressor = matches!(insert.effect(), InsertEffect::Compressor { .. });
            let width = if matches!(insert.effect(), InsertEffect::Eq { .. }) {
                360.0
            } else {
                224.0
            };
            let (toggle, action, body) = chain.card(
                ui,
                Card {
                    id: insert.id(),
                    title,
                    width,
                    bypassed: insert.bypassed(),
                },
                self,
                |ui, panel| panel.actions(ui, track, insert, index, title, palette),
                |ui, panel| {
                    ui.horizontal_top(|ui| {
                        if compressor {
                            chain.reduction(ui, Some(insert.id()), !insert.bypassed(), title);
                        }
                        ui.vertical(|ui| {
                            ScrollArea::vertical()
                                .auto_shrink(false)
                                .show(ui, |ui| {
                                    panel.device(ui, project, track, insert, palette, frame)
                                })
                                .inner
                        })
                        .inner
                    })
                    .inner
                },
            );
            self.controls.control(ui, &toggle);
            if (focus && index == 0) || reveal.as_deref() == Some(insert.id()) {
                toggle.request_focus();
                toggle.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
            }
            if toggle.clicked() {
                self.cancel_gesture();
                self.controls.dropdown.dismiss(ui.ctx());
            }
            edit = edit
                .or_else(|| {
                    action
                        .flatten()
                        .map(|command| Edit::Insert(command, frame.generation))
                })
                .or(body.flatten());
            chain.meter(ui, Some((insert.id(), title)));
        }
        let add = chain.surface(ui, 106.0, |ui| {
            if focus && inserts.is_empty() {
                let trigger = Dropdown::trigger_id(ui, "Add effect…");
                ui.memory_mut(|memory| memory.request_focus(trigger));
            }
            self.add_insert(ui, track, plugins)
        });
        if !ui.input(|input| input.pointer.primary_down()) {
            self.cancel_gesture();
        }
        edit.or_else(|| add.map(|command| Edit::Insert(command, frame.generation)))
    }

    fn device(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        track: &Track,
        insert: &Insert,
        palette: &Palette,
        frame: &Frame<'_>,
    ) -> Option<Edit> {
        match insert.effect() {
            InsertEffect::Eq { bands } => {
                let id = ui.make_persistent_id("selected band");
                self.band = ui.data(|data| data.get_temp(id).unwrap_or(0));
                let edit = self.eq(
                    ui,
                    track.id(),
                    insert.id(),
                    palette,
                    bands,
                    frame.generation,
                );
                ui.data_mut(|data| data.insert_temp(id, self.band));
                edit
            }
            InsertEffect::Compressor { .. } => {
                self.compressor(ui, project, track, insert, palette, frame.generation)
            }
            InsertEffect::Clap(sound) => {
                let id = sound.clap_id();
                let name = Plugin::name_for(frame.plugins.effects(frame.handle), id);
                plugin_details(
                    ui,
                    name,
                    id,
                    "Run plugin list --kind effect to find installed effects. \
                     Remove this insert or bypass it.",
                );
                (name.is_some() && self.controls.button(ui, "Open editor")).then(|| {
                    Edit::OpenPlugin {
                        target: insert.id().into(),
                        generation: frame.generation,
                    }
                })
            }
        }
    }

    fn add_insert(&mut self, ui: &mut Ui, track: &Track, plugins: &[Plugin]) -> Option<Command> {
        let (kind, plugin) =
            self.controls
                .pick(ui, "Add effect…", "+ Add effect", |ui, opening| {
                    let eq = choice(ui, false, "Add EQ", opening);
                    let compressor = choice(ui, false, "Add compressor", false);
                    ui.separator();
                    super::heading(ui, "Plugins");
                    plugin_choices(ui, plugins, false)
                        .map(|id| (InsertKind::Clap, Some(id.to_owned())))
                        .or_else(|| eq.then_some((InsertKind::Eq, None)))
                        .or_else(|| compressor.then_some((InsertKind::Compressor, None)))
                })?;
        Some(Command::InsertAdd {
            track: track.id().to_owned(),
            kind,
            plugin,
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "header controls act on a specific insert and use its displayed title"
    )]
    fn actions(
        &mut self,
        ui: &mut Ui,
        track: &Track,
        insert: &Insert,
        index: usize,
        title: &str,
        palette: &Palette,
    ) -> Option<Command> {
        let track_id = || track.id().to_owned();
        let id = || insert.id().to_owned();
        let on = !insert.bypassed();
        let bypass = device_chain::power(ui, &mut self.controls, title, on, palette);
        let reorder = self.controls.reorder(
            ui,
            index,
            track.inserts().len(),
            ["Move insert earlier", "Move insert later"],
        );
        let remove = device_chain::remove(ui, &mut self.controls, "Remove insert");
        reorder
            .map(|position| Command::InsertMove {
                track: track_id(),
                insert: id(),
                position,
            })
            .or_else(|| {
                bypass.then(|| Command::InsertBypass {
                    track: track_id(),
                    insert: id(),
                    on,
                })
            })
            .or_else(|| {
                remove.then(|| Command::InsertRemove {
                    track: track_id(),
                    insert: id(),
                })
            })
    }

    fn compressor(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        track: &Track,
        insert: &Insert,
        palette: &Palette,
        generation: u64,
    ) -> Option<Edit> {
        let InsertEffect::Compressor {
            settings,
            detector: source,
        } = insert.effect()
        else {
            return None;
        };
        let (values, prompt_edit) =
            self.compressor_pills(ui, track.id(), insert.id(), *settings, palette, generation);
        let detector = self.detector_picker(ui, project, track, source);
        let [threshold_db, ratio, attack_ms, release_ms, makeup_db] = values;
        let commit = (values.iter().any(Option::is_some) || detector.is_some()).then(|| {
            Edit::Insert(
                Command::InsertCompressor {
                    track: track.id().to_owned(),
                    insert: insert.id().to_owned(),
                    threshold_db,
                    ratio,
                    attack_ms,
                    release_ms,
                    makeup_db,
                    detector,
                },
                generation,
            )
        });
        commit.or(prompt_edit)
    }

    fn compressor_pills(
        &mut self,
        ui: &mut Ui,
        track: &str,
        insert: &str,
        settings: CompressorSettings,
        palette: &Palette,
        generation: u64,
    ) -> ([Option<f64>; 5], Option<Edit>) {
        let spec = effect_spec("track insert compressor");
        let defaults = CompressorSettings::default();
        let params = [
            (
                "threshold-db",
                "Threshold",
                settings.threshold_db,
                defaults.threshold_db,
                PillScale::linear(0.5, 0.1),
            ),
            (
                "ratio",
                "Ratio",
                settings.ratio,
                defaults.ratio,
                PillScale::linear(0.2, 0.05),
            ),
            (
                "attack-ms",
                "Attack",
                settings.attack_ms,
                defaults.attack_ms,
                PillScale::log(180.0, 0.1, 0.05),
            ),
            (
                "release-ms",
                "Release",
                settings.release_ms,
                defaults.release_ms,
                PillScale::log(180.0, 1.0, 0.5),
            ),
            (
                "makeup-db",
                "Makeup",
                settings.makeup_db,
                defaults.makeup_db,
                PillScale::linear(0.5, 0.1),
            ),
        ];
        let mut values = [None; 5];
        let mut prompt = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for (i, (name, label, current, default, scale)) in params.into_iter().enumerate() {
                let prefix = format!("track insert compressor {track} {insert} --{name}");
                let reset_cmd = changed(current, default)
                    .map(|val| compressor_single_param(track, insert, i, val));
                match self.pill(
                    ui, spec, name, label, current, scale, palette, prefix, reset_cmd, generation,
                ) {
                    PillEdit::Value(v) => values[i] = Some(v),
                    PillEdit::Prompt(edit) => {
                        if prompt.is_none() {
                            prompt = Some(*edit);
                        }
                    }
                    PillEdit::None => {}
                }
            }
        });
        (values, prompt)
    }

    fn detector_picker(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        track: &Track,
        source: &DetectorSource,
    ) -> Option<DetectorSource> {
        let label = match source {
            DetectorSource::Internal => "Internal".to_owned(),
            DetectorSource::Track(id) => project
                .track(id)
                .map_or_else(|_| id.clone(), detector_label),
        };
        ui.label("Detector");
        self.controls
            .pick(ui, "Detector source", &label, |ui, opening| {
                let internal = *source == DetectorSource::Internal;
                let mut next = choice(ui, internal, "Internal", opening && internal)
                    .then_some(DetectorSource::Internal);
                for other in project
                    .tracks()
                    .iter()
                    .filter(|other| other.id() != track.id())
                {
                    let selected = matches!(source, DetectorSource::Track(id) if id == other.id());
                    if choice(ui, selected, detector_label(other), opening && selected) {
                        next = Some(DetectorSource::Track(other.id().to_owned()));
                    }
                }
                next.filter(|next| next != source)
            })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "pill helper wraps label, spec bounds, scale, prompt prefix, and reset command"
    )]
    pub(super) fn pill(
        &mut self,
        ui: &mut Ui,
        spec: &CommandSpec,
        name: &str,
        label: &str,
        current: f64,
        scale: PillScale,
        palette: &Palette,
        prefix: String,
        reset_command: Option<Command>,
        generation: u64,
    ) -> PillEdit {
        let (range, unit) = bounds(spec, name);
        self.controls.pill(
            ui,
            &mut self.pills,
            name,
            label,
            current,
            range,
            if name == "ratio" { ":1" } else { unit },
            scale,
            palette,
            prefix,
            reset_command,
            generation,
        )
    }
}

impl ChainControls {
    #[expect(
        clippy::too_many_arguments,
        reason = "shared effect pill needs its value, limits, and command binding"
    )]
    pub(super) fn pill(
        &mut self,
        ui: &mut Ui,
        pills: &mut PillState,
        name: &str,
        label: &str,
        current: f64,
        range: RangeInclusive<f64>,
        unit: &str,
        scale: PillScale,
        palette: &Palette,
        prefix: String,
        reset_command: Option<Command>,
        generation: u64,
    ) -> PillEdit {
        let suffix = if unit.is_empty() || unit == ":1" {
            unit.to_owned()
        } else {
            format!(" {unit}")
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let lbl = ui.label(label);
            let id = ui.make_persistent_id(name);
            let (response, outcome) = pills.show(
                ui,
                id,
                Some(lbl.id),
                current,
                range,
                scale,
                84.0,
                palette,
                |value| format!("{value}{suffix}"),
            );
            self.control(ui, &response);
            match outcome {
                PillOutcome::None => PillEdit::None,
                PillOutcome::Commit(value) => {
                    changed(current, value).map_or(PillEdit::None, PillEdit::Value)
                }
                PillOutcome::Prompt { rect, pos, time } => {
                    PillEdit::Prompt(Box::new(Edit::Prompt {
                        prefix,
                        value: Some(current.to_string()),
                        generation: Some(generation),
                        reset: Some(PillReset {
                            rect,
                            pos,
                            time,
                            command: reset_command,
                            generation: Some(generation),
                            second_down: false,
                        }),
                    }))
                }
                PillOutcome::PromptKeyboard => PillEdit::Prompt(Box::new(Edit::Prompt {
                    prefix,
                    value: Some(current.to_string()),
                    generation: Some(generation),
                    reset: None,
                })),
            }
        })
        .inner
    }
}

fn compressor_single_param(track: &str, insert: &str, index: usize, value: f64) -> Command {
    let mut vals = [None; 5];
    vals[index] = Some(value);
    Command::InsertCompressor {
        track: track.to_owned(),
        insert: insert.to_owned(),
        threshold_db: vals[0],
        ratio: vals[1],
        attack_ms: vals[2],
        release_ms: vals[3],
        makeup_db: vals[4],
        detector: None,
    }
}

pub(super) enum PillEdit {
    None,
    Value(f64),
    Prompt(Box<Edit>),
}

#[derive(Debug, Default)]
pub(super) struct ChainControls {
    pub(super) engaged: bool,
    pub(super) ids: Vec<Id>,
    pub(super) dropdown: Dropdown,
}

impl ChainControls {
    pub(super) fn hide(&mut self, ctx: &Context) {
        self.ids.clear();
        self.engaged = false;
        self.dropdown.dismiss(ctx);
    }

    pub(super) fn keyboard(
        &mut self,
        ctx: &Context,
        gesture_active: bool,
        cancel_gesture: impl FnOnce(),
    ) -> bool {
        let escape = ctx.input(|input| input.key_pressed(Key::Escape));
        // Egui may have already cleared widget focus on Escape.
        let focused = ctx.memory(|memory| {
            self.ids
                .iter()
                .copied()
                .find(|&id| memory.has_focus(id) || (escape && memory.had_focus_last_frame(id)))
        });
        // Native Tab traversal can focus a widget while the app cycles panes.
        // Only take keyboard ownership after Alt+E or a direct interaction.
        let active =
            (self.engaged && focused.is_some()) || self.dropdown.is_open(ctx) || gesture_active;
        if !active {
            self.engaged = false;
        } else if escape && !self.dropdown.dismiss(ctx) {
            if gesture_active {
                cancel_gesture();
            } else {
                self.engaged = false;
                // Leave Escape available so a number editor discards unsubmitted text.
                if let Some(id) = focused {
                    ctx.memory_mut(|memory| memory.surrender_focus(id));
                }
            }
        }
        active
    }

    pub(super) fn control(&mut self, ui: &Ui, response: &Response) -> bool {
        self.ids.push(response.id);
        self.engaged |= response.clicked() || response.drag_started();
        show_focus(ui, response);
        if response.gained_focus() && !ui.clip_rect().contains_rect(response.rect) {
            response.scroll_to_me(None);
        }
        response.clicked()
    }

    pub(super) fn button(&mut self, ui: &mut Ui, label: &str) -> bool {
        let response = ui.button(label);
        self.control(ui, &response)
    }

    pub(super) fn reorder(
        &mut self,
        ui: &mut Ui,
        index: usize,
        len: usize,
        labels: [&str; 2],
    ) -> Option<usize> {
        let mut next = None;
        for (enabled, arrow, label, position) in [
            (index > 0, "←", labels[0], index),
            (index + 1 < len, "→", labels[1], index + 2),
        ] {
            let response = ui
                .add_enabled(enabled, egui::Button::new(arrow))
                .accessible_name(label)
                .on_hover_text(label);
            if self.control(ui, &response) {
                next = Some(position);
            }
        }
        next
    }

    pub(super) fn pick<T>(
        &mut self,
        ui: &mut Ui,
        label: &'static str,
        shown: &str,
        choices: impl FnOnce(&mut Ui, bool) -> Option<T>,
    ) -> Option<T> {
        self.ids.push(Dropdown::trigger_id(ui, label));
        let value = self.dropdown.show(ui, label, shown, choices);
        self.engaged |= self.dropdown.is_open(ui.ctx()) || value.is_some();
        value
    }
}

pub(super) fn plugin_choices<'a>(
    ui: &mut Ui,
    plugins: &'a [Plugin],
    opening: bool,
) -> Option<&'a str> {
    if plugins.is_empty() {
        ui.weak("No CLAP effects found");
    }
    let mut picked = None;
    for (index, plugin) in plugins.iter().enumerate() {
        let mut text = egui::text::LayoutJob::default();
        let style = egui::FontSelection::Default;
        RichText::new(&plugin.name).append_to(
            &mut text,
            ui.style(),
            style.clone(),
            egui::Align::Center,
        );
        if !plugin.vendor.is_empty() {
            RichText::new(format!(" · {}", plugin.vendor))
                .weak()
                .append_to(&mut text, ui.style(), style, egui::Align::Center);
        }
        if ui
            .push_id(&plugin.id, |ui| {
                choice(ui, false, text, opening && index == 0)
            })
            .inner
        {
            picked = Some(plugin.id.as_str());
        }
    }
    picked
}

fn detector_label(track: &Track) -> String {
    if track.name().is_empty() {
        track.id().to_owned()
    } else {
        format!("{} · {}", track.id(), track.name())
    }
}

pub(super) fn changed(current: f64, value: f64) -> Option<f64> {
    ((value - current).abs() > f64::EPSILON).then_some(value)
}

fn effect_spec(name: &str) -> &'static CommandSpec {
    ff_core::registry()
        .iter()
        .find(|spec| spec.name == name)
        .expect("the insert editor uses registered commands")
}

fn bounds(spec: &CommandSpec, name: &str) -> (RangeInclusive<f64>, &'static str) {
    spec.params
        .iter()
        .find_map(|param| match param.ty {
            ParamType::Float {
                min,
                max: Some(max),
                unit,
            } if param.name == name => Some((min..=max, unit)),
            _ => None,
        })
        .expect("insert controls use bounded floats from the registry")
}
