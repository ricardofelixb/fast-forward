//! Track inserts share the session registry with the CLI, independent of the inspector below.
mod eq;
mod spectrum;

use std::ops::RangeInclusive;

use egui::{Context, DragValue, Id, Key, PointerButton, Response, RichText, ScrollArea, Ui};
use ff_core::{
    Command, CommandSpec, DetectorSource, Insert, InsertEffect, InsertKind, ParamType, Project,
    Track,
};

use crate::{
    Palette,
    patch_panel::{Edit, Frame, graphs::Drag, plugin_details},
    plugin_catalog::Plugin,
    settings::{Dropdown, choice},
    theme::show_focus,
};

#[derive(Debug, Default)]
pub(crate) struct EffectsPanel {
    open: bool,
    focus_header: bool,
    controls: ChainControls,
    stamp: Option<(u64, u64, String)>,
    selected: Option<String>,
    band: usize,
    graph_drag: Option<Drag>,
    number_drag: Option<(Id, f64)>,
    spectrum: spectrum::Spectrum,
}

impl EffectsPanel {
    pub(crate) fn focus(&mut self) {
        self.open = true;
        self.focus_header = true;
        self.controls.engaged = true;
    }

    pub(crate) fn select(&mut self, id: &str) {
        self.selected = Some(id.to_owned());
        self.band = 0;
        self.cancel_gesture();
    }

    pub(crate) fn hide(&mut self, ctx: &Context) {
        self.spectrum.hide();
        self.controls.hide(ctx);
        self.cancel_gesture();
    }

    pub(crate) fn keyboard(&mut self, ctx: &Context) -> bool {
        let graph = &mut self.graph_drag;
        let number = &mut self.number_drag;
        self.controls
            .keyboard(ctx, graph.is_some() || number.is_some(), || {
                *graph = None;
                *number = None;
            })
    }

    fn cancel_gesture(&mut self) -> bool {
        let graph = self.graph_drag.take();
        self.number_drag.take().is_some() || graph.is_some()
    }

    pub(crate) fn draw(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        track: Option<&Track>,
        palette: &Palette,
        frame: &Frame<'_>,
    ) -> Option<Edit> {
        let stamp = (frame.generation, frame.status.revision);
        let Some(track) = track else {
            self.hide(ui.ctx());
            return None;
        };
        if self
            .stamp
            .as_ref()
            .is_none_or(|(generation, _, id)| (*generation, id.as_str()) != (stamp.0, track.id()))
        {
            self.selected = None;
            self.band = 0;
            self.controls.dropdown.dismiss(ui.ctx());
        }
        if self
            .stamp
            .as_ref()
            .is_none_or(|(generation, revision, id)| {
                (*generation, *revision, id.as_str()) != (stamp.0, stamp.1, track.id())
            })
        {
            self.stamp = Some((stamp.0, stamp.1, track.id().to_owned()));
            self.cancel_gesture();
        }
        if !ui.is_enabled() {
            self.cancel_gesture();
        }
        self.controls.ids.clear();
        let max_height = ui.available_height() * 0.66;
        let edit = egui::Frame::new()
            .fill(palette.lighter_background)
            .inner_margin(6)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let arrow = if self.open { "▾" } else { "▸" };
                let header = ui.button(
                    RichText::new(format!("{arrow} Track effects · {}", track.inserts().len()))
                        .strong(),
                );
                self.controls.control(ui, &header);
                if std::mem::take(&mut self.focus_header) {
                    header.request_focus();
                }
                if header.clicked() {
                    self.open = !self.open;
                    self.cancel_gesture();
                    self.controls.dropdown.dismiss(ui.ctx());
                }
                if !self.open || ui.available_width() < 90.0 {
                    self.spectrum.hide();
                    return None;
                }
                ScrollArea::vertical()
                    .id_salt(("inserts", stamp.0, track.id()))
                    .max_height((max_height - header.rect.height() - 12.0).max(0.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.push_id((stamp.0, track.id()), |ui| {
                            self.chain(ui, project, track, palette, frame)
                        })
                        .inner
                    })
                    .inner
            })
            .inner;
        if !ui.input(|input| input.pointer.primary_down()) {
            self.cancel_gesture();
        }
        ui.separator();
        edit
    }

    fn chain(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        track: &Track,
        palette: &Palette,
        frame: &Frame<'_>,
    ) -> Option<Edit> {
        let inserts = track.inserts();
        let plugins = frame.plugins.effects(frame.handle);
        let command = |command| Edit::Insert(command, frame.generation);
        let mut index = inserts
            .iter()
            .position(|insert| Some(insert.id()) == self.selected.as_deref())
            .unwrap_or_else(|| {
                self.selected = inserts.first().map(|insert| insert.id().to_owned());
                self.band = 0;
                0
            });
        if inserts.is_empty() {
            ui.label("No inserts");
        }
        for (i, insert) in inserts.iter().enumerate() {
            let kind = match insert.effect() {
                InsertEffect::Eq { .. } => "EQ",
                InsertEffect::Compressor { .. } => "Compressor",
                InsertEffect::Clap(sound) => {
                    let id = sound.clap_id();
                    Plugin::name_for(plugins, id).unwrap_or(id)
                }
            };
            if self
                .controls
                .row(ui, insert.id(), i, i == index, kind, insert.bypassed())
                .clicked()
            {
                index = i;
                self.select(insert.id());
                self.controls.dropdown.dismiss(ui.ctx());
            }
        }
        let menu_width = ui.available_width();
        let add = ui
            .horizontal_wrapped(|ui| {
                let eq = self.button(ui, "Add EQ");
                let compressor = self.button(ui, "Add compressor");
                let plugin =
                    self.controls
                        .pick(ui, "Add plugin…", "Add plugin…", |ui, opening| {
                            ui.set_width(menu_width);
                            plugin_choices(ui, plugins, opening)
                        });
                let (kind, plugin) = if let Some(plugin) = plugin {
                    (InsertKind::Clap, Some(plugin.to_owned()))
                } else if eq {
                    (InsertKind::Eq, None)
                } else if compressor {
                    (InsertKind::Compressor, None)
                } else {
                    return None;
                };
                Some(Command::InsertAdd {
                    track: track.id().to_owned(),
                    kind,
                    plugin,
                })
            })
            .inner
            .map(command);
        let Some(insert) = inserts.get(index) else {
            self.spectrum.hide();
            return add;
        };
        if matches!(insert.effect(), InsertEffect::Eq { .. }) {
            self.spectrum
                .update(ui.ctx(), project, track.id(), insert, frame);
        } else {
            self.spectrum.hide();
        }
        ui.push_id(insert.id(), |ui| {
            ui.separator();
            let actions = ui
                .horizontal_wrapped(|ui| self.actions(ui, track, insert, index))
                .inner
                .map(command);
            let edit = match insert.effect() {
                InsertEffect::Eq { bands } => self
                    .eq(ui, track.id(), insert.id(), palette, bands)
                    .map(command),
                InsertEffect::Compressor { .. } => {
                    self.compressor(ui, project, track, insert).map(command)
                }
                InsertEffect::Clap(sound) => {
                    let id = sound.clap_id();
                    let name = Plugin::name_for(plugins, id);
                    plugin_details(
                        ui,
                        name,
                        id,
                        "Run plugin list --kind effect to find installed effects. \
                         Remove this insert or bypass it.",
                    );
                    (name.is_some() && self.button(ui, "Open editor")).then(|| Edit::OpenPlugin {
                        target: insert.id().into(),
                        generation: frame.generation,
                    })
                }
            };
            add.or(actions).or(edit)
        })
        .inner
    }

    fn button(&mut self, ui: &mut Ui, label: &str) -> bool {
        self.controls.button(ui, label)
    }

    fn actions(
        &mut self,
        ui: &mut Ui,
        track: &Track,
        insert: &Insert,
        index: usize,
    ) -> Option<Command> {
        let track_id = || track.id().to_owned();
        let id = || insert.id().to_owned();
        let reorder = self.controls.reorder(
            ui,
            index,
            track.inserts().len(),
            ["Move insert earlier", "Move insert later"],
        );
        let on = !insert.bypassed();
        let bypass = self.button(ui, if on { "Bypass" } else { "Enable" });
        let remove = self.button(ui, "Remove insert");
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
    ) -> Option<Command> {
        let InsertEffect::Compressor {
            settings,
            detector: source,
        } = insert.effect()
        else {
            return None;
        };
        let spec = effect_spec("track insert compressor");
        let mut value =
            |name, label, current, step| self.number(ui, spec, name, label, current, step);
        let threshold_db = value("threshold-db", "Threshold", settings.threshold_db, 0.1);
        let ratio = value("ratio", "Ratio", settings.ratio, 0.1);
        let attack_ms = value("attack-ms", "Attack", settings.attack_ms, 0.1);
        let release_ms = value("release-ms", "Release", settings.release_ms, 1.0);
        let makeup_db = value("makeup-db", "Makeup", settings.makeup_db, 0.1);
        let label = match source {
            DetectorSource::Internal => "Internal".to_owned(),
            DetectorSource::Track(id) => project
                .track(id)
                .map_or_else(|_| id.clone(), detector_label),
        };
        ui.label("Detector");
        let detector = self
            .controls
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
            });
        ([threshold_db, ratio, attack_ms, release_ms, makeup_db]
            .iter()
            .any(Option::is_some)
            || detector.is_some())
        .then(|| Command::InsertCompressor {
            track: track.id().to_owned(),
            insert: insert.id().to_owned(),
            threshold_db,
            ratio,
            attack_ms,
            release_ms,
            makeup_db,
            detector,
        })
    }

    fn number(
        &mut self,
        ui: &mut Ui,
        spec: &CommandSpec,
        name: &str,
        label: &str,
        current: f64,
        step: f64,
    ) -> Option<f64> {
        let (range, unit) = bounds(spec, name);
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(label);
            let id = ui.next_auto_id();
            // The registry sees only the released value, never the drag preview.
            let pending = self.number_drag.filter(|(active, _)| *active == id);
            let mut value = pending.map_or(current, |(_, value)| value);
            let suffix = if name == "ratio" {
                ":1".to_owned()
            } else {
                format!(" {unit}")
            };
            let response = ui
                .add(
                    DragValue::new(&mut value)
                        .range(range)
                        .speed(step)
                        .custom_formatter(|value, _| value.to_string())
                        .suffix(suffix)
                        .update_while_editing(false),
                )
                .labelled_by(label.id);
            self.controls.control(ui, &response);
            let primary = PointerButton::Primary;
            if response.dragged_by(primary) {
                if response.drag_started_by(primary) || pending.is_some() {
                    self.number_drag = Some((id, value));
                }
                None
            } else if response.drag_stopped_by(primary) {
                pending.and_then(|_| changed(current, value))
            } else if response.dragged() || response.drag_stopped() {
                // DragValue also changes for non-primary drags. Discard those values.
                None
            } else {
                changed(current, value)
            }
        })
        .inner
    }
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

    pub(super) fn row(
        &mut self,
        ui: &mut Ui,
        id: &str,
        index: usize,
        selected: bool,
        kind: &str,
        bypassed: bool,
    ) -> Response {
        let bypass = if bypassed { " · bypassed" } else { "" };
        let row = ui
            .push_id(id, |ui| {
                ui.selectable_label(selected, format!("{}. {kind}{bypass}", index + 1))
            })
            .inner;
        self.control(ui, &row);
        row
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
            (index > 0, "↑", labels[0], index),
            (index + 1 < len, "↓", labels[1], index + 2),
        ] {
            let response = ui
                .add_enabled(enabled, egui::Button::new(arrow))
                .accessible_name(label);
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

fn changed(current: f64, value: f64) -> Option<f64> {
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
