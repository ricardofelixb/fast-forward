use egui::{
    Align, Context, Frame as Surface, Label, Layout, Margin, PointerButton, RichText, Role,
    ScrollArea, TextStyle, TextWrapMode, Ui, WidgetInfo, WidgetText, style::ScrollAnimation, vec2,
};
use ff_core::{
    Block, BlockKind, BlockParam, BlockParamType, Cable, CatalogEntry, CatalogId, CatalogKind,
    CatalogOrigin, CatalogPayload, Clip, Command, Pad, Patch, Project, Track, factory_copy,
};
use ff_engine::{Request, SessionHandle};
use serde_json::Value;

use crate::{
    Palette,
    keys::{self, PatchAction},
    patch_picker::Mode,
    piano_roll,
    plugin_catalog::{Plugin, PluginCatalog},
    theme::show_focus,
};

pub(crate) mod audio;
mod graphs;
pub(crate) mod kit;
pub(crate) mod pill;

pub(crate) mod device_chain;
pub(crate) mod effects;
pub(crate) mod return_effects;

const BLOCK_SET: &str = "block set";
pub(crate) const COMMANDS: &[&str] = &[BLOCK_SET, "batch", "patch new", "track patch"];

#[derive(Debug, Default)]
pub(crate) struct PatchPanel {
    pub(crate) pending: Option<FactoryEdit>,
    track: Option<String>,
    cursor: usize,
    kit_reference: Option<String>,
    pad_cursor: usize,
    pad_sound_focused: bool,
    reveal: bool,
    drag: Option<graphs::Drag>,
    stamp: Option<(u64, u64)>,
    routing: Routing,
    plugin_id: Option<String>,
}

pub(crate) struct Frame<'a> {
    pub(crate) status: &'a ff_engine::Status,
    pub(crate) handle: &'a SessionHandle,
    pub(crate) plugins: &'a PluginCatalog,
    pub(crate) audio_clip: Option<&'a Clip>,
    pub(crate) generation: u64,
    pub(crate) peak: f32,
    pub(crate) motion: bool,
    pub(crate) meters: &'a ff_dsp::MeterFrame,
}

pub(crate) enum Edit {
    Set(Command),
    Insert(Command, u64),
    ReturnEffect(Command, u64),
    OpenPlugin {
        target: String,
        generation: u64,
    },
    Parameters(Request, u64),
    Prompt {
        prefix: String,
        value: Option<String>,
        generation: Option<u64>,
        reset: Option<pill::PillReset>,
    },
    Form(Form, Option<String>),
    SaveToLibrary(LibrarySave, Option<String>),
    Pick(String, Mode),
    Batch(Request, Option<&'static str>),
    Error(String),
}

#[derive(Debug)]
pub(crate) enum Form {
    Kit(kit::Form),
    LibraryName(LibrarySave),
}

impl Form {
    pub(crate) fn title(&self) -> &'static str {
        match self {
            Self::Kit(form) => form.title(),
            Self::LibraryName(_) => "That name already exists. New name:",
        }
    }

    pub(crate) fn submit(&self, project: &Project, text: &str) -> Result<Edit, String> {
        match self {
            Self::Kit(form) => form.submit(project, text),
            Self::LibraryName(save) => Ok(Edit::SaveToLibrary(save.clone(), Some(text.into()))),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct LibrarySave {
    source: String,
    kind: CatalogKind,
    pub(crate) name: String,
    pub(crate) generation: u64,
}

impl LibrarySave {
    pub(crate) fn command(&self, alias: Option<String>, replace: bool) -> Command {
        match self.kind {
            CatalogKind::Kit => Command::KitExport {
                kit: self.source.clone(),
                file: None,
                r#as: alias,
                replace,
            },
            CatalogKind::Patch => Command::PatchExport {
                patch: self.source.clone(),
                file: None,
                r#as: alias,
                replace,
            },
        }
    }
}

#[derive(Debug)]
pub(crate) struct FactoryEdit {
    source: String,
    copy: String,
    track: String,
    pad: Option<kit::PadSlot>,
    changes: Vec<(String, Value)>,
    generation: u64,
}

impl FactoryEdit {
    pub(crate) fn question(&self) -> String {
        format!(
            "{} is a factory patch: y copies it to {} and edits the copy, Esc cancels",
            self.source, self.copy,
        )
    }

    pub(crate) fn confirm(self, project: &Project) -> Option<Edit> {
        let (source, (copy, commands)) = if let Some(slot) = &self.pad {
            let pad = slot.pad(project).ok()??;
            let (_, id) = project.resolve_pad(CatalogOrigin::Project, pad).ok()?;
            let (copy, create) = project.factory_patch_new(id)?;
            let assign = slot.set(copy.clone(), None, None);
            (id, (copy, vec![create, assign]))
        } else {
            let track = project.track(&self.track).ok()?;
            (
                project.track_sound(track)?.id,
                factory_copy(project, &self.track)?,
            )
        };
        if copy != self.copy || project.sound_reference(source) != self.source {
            return None;
        }
        let commands = commands
            .into_iter()
            .chain(block_sets(&self.copy, self.changes));
        Some(Edit::Parameters(
            Request::Batch((1..).zip(commands).collect()),
            self.generation,
        ))
    }
}

#[derive(Clone, Copy)]
struct PatchTarget<'a> {
    patch: &'a Patch,
    id: CatalogId<'a>,
    pad: Option<(CatalogId<'a>, &'a Pad)>,
}

impl PatchPanel {
    pub(crate) fn enter(&mut self) {
        self.pad_sound_focused = false;
        self.reveal = true;
    }

    pub(crate) fn tab_to_pad_sound(&mut self, project: &Project, track: &Track) -> bool {
        let sound = project.track_sound(track);
        self.sync(project, Some(track), sound);
        self.pad_sound_focused = !self.pad_sound_focused
            && self.kit_reference.is_some()
            && self
                .target(project, sound)
                .is_some_and(|target| parameters(target.patch).next().is_some());
        self.reveal |= self.pad_sound_focused;
        self.pad_sound_focused
    }

    fn target<'a>(
        &self,
        project: &'a Project,
        sound: Option<CatalogEntry<'a>>,
    ) -> Option<PatchTarget<'a>> {
        let sound = sound?;
        match sound.payload {
            CatalogPayload::Patch(patch) => Some(PatchTarget {
                patch,
                id: sound.id,
                pad: None,
            }),
            CatalogPayload::Kit(kit) => {
                let pad = kit.pads().get(self.pad_cursor)?;
                let (patch, id) = project.resolve_pad(sound.id.origin, pad).ok()?;
                Some(PatchTarget {
                    patch,
                    id,
                    pad: Some((sound.id, pad)),
                })
            }
            _ => None,
        }
    }

    fn reset_parameters(&mut self) {
        self.cursor = 0;
        self.pad_sound_focused = false;
        self.cancel_drag();
    }

    pub(crate) fn cancel_drag(&mut self) -> bool {
        self.drag.take().is_some()
    }

    fn sync(&mut self, project: &Project, track: Option<&Track>, sound: Option<CatalogEntry<'_>>) {
        let kit_reference = sound
            .filter(|item| matches!(item.payload, CatalogPayload::Kit(_)))
            .map(|item| item.id.reference());
        if self.track.as_deref() != track.map(Track::id)
            || self.kit_reference.as_deref() != kit_reference.as_deref()
        {
            self.track = track.map(|t| t.id().to_owned());
            self.kit_reference = kit_reference.map(std::borrow::Cow::into_owned);
            self.pad_cursor = 0;
            self.reset_parameters();
            self.reveal = true;
        }
        if let Some(CatalogPayload::Kit(kit)) = sound.map(|item| item.payload) {
            let last = kit.pads().len().saturating_sub(1);
            if self.pad_cursor > last {
                self.pad_cursor = last;
                self.reset_parameters();
                self.reveal = true;
            }
        }
        let count = self
            .target(project, sound)
            .map_or(0, |target| parameters(target.patch).count());
        if count == 0 {
            self.pad_sound_focused = false;
        }
        let last = count.saturating_sub(1);
        if self.cursor > last {
            self.cursor = last;
            self.reveal = true;
        }
    }

    fn kit_key(
        &mut self,
        action: kit::Action,
        project: &Project,
        track: &Track,
        generation: u64,
    ) -> Option<Edit> {
        let sound = project.track_sound(track);
        if matches!(action, kit::Action::SaveToLibrary) {
            let sound = sound?;
            return Some(Edit::SaveToLibrary(
                LibrarySave {
                    source: sound.id.reference().into_owned(),
                    kind: sound.kind(),
                    name: sound.id.name.into(),
                    generation,
                },
                None,
            ));
        }
        if let kit::Action::Move(delta) = action {
            let CatalogPayload::Kit(kit) = sound?.payload else {
                return None;
            };
            let last = kit.pads().len().saturating_sub(1);
            let cursor = self
                .pad_cursor
                .saturating_add_signed(isize::from(delta))
                .min(last);
            if cursor != self.pad_cursor {
                self.pad_cursor = cursor;
                self.reset_parameters();
            }
            self.reveal = true;
            return None;
        }
        kit::edit(action, project, track, self.pad_cursor)
    }

    pub(crate) fn input(
        &mut self,
        ctx: &Context,
        project: &Project,
        track: &Track,
        generation: u64,
    ) -> (bool, Option<Edit>) {
        let sound = project.track_sound(track);
        self.sync(project, Some(track), sound);
        let is_kit = self.kit_reference.is_some();
        if let Some(action) = keys::kit_pressed(ctx, is_kit, !self.pad_sound_focused) {
            return (true, self.kit_key(action, project, track, generation));
        }
        if (!is_kit || self.pad_sound_focused)
            && let Some(target) = self.target(project, sound)
            && let Some((action, delta)) = keys::patch_pressed(ctx, !is_kit)
        {
            return (
                true,
                self.key((action, delta), project, track, target, generation),
            );
        }
        (false, None)
    }

    fn key(
        &mut self,
        (action, delta): (PatchAction, i8),
        project: &Project,
        track: &Track,
        target: PatchTarget<'_>,
        generation: u64,
    ) -> Option<Edit> {
        self.cancel_drag();
        let patch = target.patch;
        if matches!(action, PatchAction::Routing) {
            self.routing.open = !self.routing.open;
            self.routing.reveal = true;
            self.reveal = false;
            return None;
        }
        self.reveal = true;
        if matches!(action, PatchAction::Row) {
            self.cursor = self
                .cursor
                .saturating_add_signed(isize::from(delta))
                .min(parameters(patch).count().saturating_sub(1));
            return None;
        }
        let (block, param) = parameters(patch).nth(self.cursor)?;
        let PatchAction::Step(large) = action else {
            return Some(Edit::Prompt {
                prefix: format!(
                    "{BLOCK_SET} {} {}.{}",
                    project.sound_reference(target.id),
                    block.id(),
                    param.name,
                ),
                value: None,
                generation: None,
                reset: None,
            });
        };
        let value = step(param, &block.value(param.name)?, delta, large)?;
        self.set_values(
            project,
            track,
            target,
            generation,
            block,
            vec![(param.name, value)],
        )
    }

    fn set_values(
        &mut self,
        project: &Project,
        track: &Track,
        target: PatchTarget<'_>,
        generation: u64,
        block: &Block,
        values: graphs::Values,
    ) -> Option<Edit> {
        let changes: Vec<_> = values
            .into_iter()
            .filter(|(name, value)| block.value(name).as_ref() != Some(value))
            .map(|(name, value)| (format!("{}.{name}", block.id()), value))
            .collect();
        if changes.is_empty() {
            return None;
        }
        if let Some((kit, _)) = target.pad
            && kit.origin == CatalogOrigin::Factory
        {
            return Some(kit::copy_before_edit(track, kit));
        }
        if target.id.origin == CatalogOrigin::Factory {
            let copy = if target.pad.is_some() {
                project.factory_patch_new(target.id)?.0
            } else {
                factory_copy(project, track.id())?.0
            };
            self.pending = Some(FactoryEdit {
                source: project.sound_reference(target.id).into_owned(),
                copy,
                track: track.id().into(),
                pad: target
                    .pad
                    .map(|(kit, pad)| kit::PadSlot::existing(track, kit, pad)),
                changes,
                generation,
            });
            None
        } else {
            let mut commands = block_sets(target.patch.name(), changes);
            let first = commands.next()?;
            let request = if commands.len() == 0 {
                first.into()
            } else {
                Request::Batch((1..).zip(std::iter::once(first).chain(commands)).collect())
            };
            Some(Edit::Parameters(request, generation))
        }
    }

    pub(crate) fn draw(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        track: &Track,
        palette: &Palette,
        focused: bool,
        frame: &Frame<'_>,
    ) -> (bool, Option<Edit>) {
        let sound = project.track_sound(track);
        self.sync(project, Some(track), sound);
        let stamp = (frame.generation, frame.status.revision);
        if self.stamp.replace(stamp) != Some(stamp) || !ui.is_enabled() {
            self.cancel_drag();
        }
        let is_kit = self.kit_reference.is_some();
        let mut action = kit::toolbar(ui, is_kit, sound.is_some());
        let mut selected = false;
        let mut edit = None;
        ScrollArea::both()
            .min_scrolled_height(0.0)
            .auto_shrink(false)
            .show(ui, |ui| {
                let Some(item) = sound else {
                    edit = track
                        .clap_id()
                        .and_then(|id| self.draw_plugin(ui, track, id, frame, focused));
                    return;
                };
                if let CatalogPayload::Kit(kit) = item.payload {
                    let previous = self.pad_cursor;
                    let (pad_selected, pad_action) = kit::draw(
                        ui,
                        kit,
                        item.id,
                        &mut self.pad_cursor,
                        !self.pad_sound_focused && std::mem::take(&mut self.reveal),
                    );
                    if previous != self.pad_cursor {
                        self.reset_parameters();
                    } else if pad_selected {
                        self.pad_sound_focused = false;
                        self.cancel_drag();
                    }
                    selected = pad_selected;
                    action = action.or(pad_action);
                }
                let target = self.target(project, sound);
                if let CatalogPayload::Kit(kit) = item.payload
                    && let Some(pad) = kit.pads().get(self.pad_cursor)
                {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Target patch:");
                        if target.is_some_and(|target| parameters(target.patch).next().is_some()) {
                            ui.weak(if focused && self.pad_sound_focused {
                                "Up/Down: select parameter"
                            } else {
                                "Tab: focus sound"
                            });
                        }
                    });
                    if target.is_none() {
                        let missing = format!("{} (missing)", pad.patch);
                        ui.add(Label::new(&missing).truncate())
                            .on_hover_text(missing);
                    }
                }
                if let Some(target) = target {
                    let activity = activity(project, track, frame);
                    let parameter_focus = focused && (!is_kit || self.pad_sound_focused);
                    let id = (target.id.origin.as_str(), target.id.name);
                    let (graph_selected, change) = ui
                        .push_id(id, |ui| {
                            self.draw_patch(ui, target, palette, parameter_focus, activity)
                        })
                        .inner;
                    if graph_selected && is_kit {
                        self.pad_sound_focused = true;
                    }
                    selected |= graph_selected;
                    if let Some((block, values)) = change {
                        edit = self.set_values(
                            project,
                            track,
                            target,
                            frame.generation,
                            block,
                            values,
                        );
                        if self.pending.is_some() {
                            // A pointer edit queues confirmation after the status line was drawn.
                            ui.ctx().request_repaint();
                        }
                    }
                }
            });
        if !ui.input(|input| input.pointer.button_down(PointerButton::Primary)) {
            self.cancel_drag();
        }
        let edit = edit.or_else(|| {
            action.and_then(|action| self.kit_key(action, project, track, frame.generation))
        });
        (selected, edit)
    }

    fn draw_plugin(
        &mut self,
        ui: &mut Ui,
        track: &Track,
        id: &str,
        frame: &Frame<'_>,
        focused: bool,
    ) -> Option<Edit> {
        if self.plugin_id.as_deref() != Some(id) {
            self.plugin_id = Some(id.into());
            self.reveal = true;
        }
        let name = Plugin::name_for(frame.plugins.instruments(frame.handle), id);
        Surface::new()
            .inner_margin(Margin::symmetric(6, 2))
            .show(ui, |ui| {
                plugin_details(
                    ui,
                    name,
                    id,
                    "Run plugin list to find installed instruments. \
                     Replace this one with track plugin or track patch.",
                );
                name?;
                let button = ui
                    .push_id((frame.generation, track.id(), id), |ui| {
                        ui.button("Open editor")
                    })
                    .inner;
                let opened = button.clicked();
                if (focused && ui.is_enabled() && std::mem::take(&mut self.reveal)) || opened {
                    button.request_focus();
                } else if !focused {
                    button.surrender_focus();
                }
                show_focus(ui, &button);
                opened.then(|| Edit::OpenPlugin {
                    target: track.id().into(),
                    generation: frame.generation,
                })
            })
            .inner
    }

    fn draw_patch<'a>(
        &mut self,
        ui: &mut Ui,
        target: PatchTarget<'a>,
        palette: &Palette,
        focused: bool,
        activity: graphs::Activity,
    ) -> (bool, Option<(&'a Block, graphs::Values)>) {
        let patch = target.patch;
        let mut selected = false;
        let mut change = None;
        Surface::new()
            .inner_margin(Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.horizontal_wrapped(|ui| {
                    if target.pad.is_some() || target.id.origin == CatalogOrigin::Factory {
                        heading(
                            ui,
                            format!("{} ({})", patch.name(), target.id.origin.as_str()),
                        );
                    } else {
                        heading(ui, patch.name());
                    }
                    self.routing.draw_toggle(ui);
                });
                self.routing.draw_cables(ui, patch);
                let mut index = 0;
                let wide = ui.available_width() >= 420.0 && patch.blocks().len() > 1;
                if wide {
                    ui.separator();
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let count = patch.blocks().len();
                        let col_width = ((ui.available_width()
                            - 10.0 * (count.saturating_sub(1)) as f32)
                            / count as f32)
                            .clamp(168.0, 240.0);
                        for (block_i, block) in patch.blocks().iter().enumerate() {
                            if block_i > 0 {
                                ui.separator();
                            }
                            ui.allocate_ui_with_layout(
                                vec2(col_width, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(col_width);
                                    let (sel, chg) = self.draw_block(
                                        ui,
                                        block,
                                        palette,
                                        focused || selected,
                                        activity,
                                        &mut index,
                                    );
                                    selected |= sel;
                                    if chg.is_some() {
                                        change = chg;
                                    }
                                },
                            );
                        }
                    });
                } else {
                    for block in patch.blocks() {
                        ui.separator();
                        let (sel, chg) = self.draw_block(
                            ui,
                            block,
                            palette,
                            focused || selected,
                            activity,
                            &mut index,
                        );
                        selected |= sel;
                        if chg.is_some() {
                            change = chg;
                        }
                    }
                }
            });
        (selected, change)
    }

    fn draw_block<'a>(
        &mut self,
        ui: &mut Ui,
        block: &'a Block,
        palette: &Palette,
        focused: bool,
        activity: graphs::Activity,
        index: &mut usize,
    ) -> (bool, Option<(&'a Block, graphs::Values)>) {
        let mut selected = false;
        block_heading(ui, block, palette, activity);
        let graph = ui
            .push_id(block.id(), |ui| {
                graphs::draw(ui, block, palette, activity, &mut self.drag)
            })
            .inner;
        if let Some(name) = graph.select
            && let Some(cursor) = block
                .kind()
                .spec()
                .params
                .iter()
                .filter(|param| editable(param))
                .position(|param| param.name == name)
        {
            self.cursor = *index + cursor;
            self.reveal = false;
            selected = true;
        }
        self.draw_parameters(
            ui,
            block,
            palette,
            focused || selected,
            &graph.values,
            index,
        );
        let change = graph.commit.then_some((block, graph.values));
        (selected, change)
    }

    fn draw_parameters(
        &mut self,
        ui: &mut Ui,
        block: &Block,
        palette: &Palette,
        focused: bool,
        values: &graphs::Values,
        index: &mut usize,
    ) {
        ui.horizontal_wrapped(|ui| {
            for param in block.kind().spec().params {
                let editable = editable(param);
                let selected = focused && editable && *index == self.cursor;
                *index += usize::from(editable);
                let value = values
                    .iter()
                    .find(|(name, _)| *name == param.name)
                    .map(|(_, value)| value.clone())
                    .or_else(|| block.value(param.name));
                let row = parameter_label(ui, param, value, palette, selected);
                if selected && std::mem::take(&mut self.reveal) {
                    row.scroll_to_me_animation(None, ScrollAnimation::none());
                }
            }
        });
    }
}

#[derive(Debug, Default)]
struct Routing {
    open: bool,
    reveal: bool,
}

impl Routing {
    fn draw_toggle(&mut self, ui: &mut Ui) {
        let icon = if self.open { '▾' } else { '▸' };
        let response = ui.button(format!("{icon} Routing"));
        if response.clicked() {
            self.open = !self.open;
        }
        response.widget_info(|| {
            WidgetInfo::labeled(Role::DisclosureTriangle, response.enabled(), "Routing")
        });
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_expanded(self.open));
        if std::mem::take(&mut self.reveal) {
            response.scroll_to_me_animation(Some(Align::TOP), ScrollAnimation::none());
        }
    }

    fn draw_cables(&self, ui: &mut Ui, patch: &Patch) {
        if self.open {
            if patch.cables().is_empty() {
                ui.label("No cables");
            }
            for cable in patch.cables() {
                ui.label(cable_text(patch, cable));
            }
        }
    }
}

fn block_heading(ui: &mut Ui, block: &Block, palette: &Palette, activity: graphs::Activity) {
    ui.horizontal_wrapped(|ui| {
        heading(ui, format!("{} {}", block.id(), block.kind().spec().name));
        let hint = match block.kind() {
            BlockKind::Filter => "↔ cutoff   ↕ resonance",
            BlockKind::Env => {
                let colour = if activity.strength > 0.0 {
                    palette.accent()
                } else {
                    palette.dark_foreground
                };
                ui.label(RichText::new(activity.label).small().color(colour));
                "Drag points"
            }
            _ => return,
        };
        ui.label(RichText::new(hint).small().color(palette.dark_foreground));
    });
}

fn activity(project: &Project, track: &Track, frame: &Frame<'_>) -> graphs::Activity {
    let transport = &frame.status.transport;
    let position = transport.position;
    let note = transport.playing
        && project.audible(track)
        && track.clips().iter().any(|clip| {
            if clip.muted() || !(clip.start().beats()..clip.end().beats()).contains(&position) {
                return false;
            }
            let beat = piano_roll::view::playhead(clip, position);
            clip.notes()
                .iter()
                .any(|note| (note.start().beats()..note.end().beats()).contains(&beat))
        });
    let db = crate::live_meters::dbfs(frame.peak);
    let floor = ff_dsp::METER_FLOOR_DBFS;
    let signal = db > floor;
    let label = if note {
        "NOTE"
    } else if signal {
        "SIGNAL"
    } else {
        "IDLE"
    };
    let strength = if signal && frame.motion {
        ((db - floor) / -floor).clamp(0.08, 1.0)
    } else if note || signal {
        1.0
    } else {
        0.0
    };
    graphs::Activity { label, strength }
}

fn block_sets(
    patch: &str,
    changes: Vec<(String, Value)>,
) -> impl ExactSizeIterator<Item = Command> + '_ {
    changes
        .into_iter()
        .map(move |(parameter, value)| Command::BlockSet {
            patch: patch.into(),
            parameter,
            value,
        })
}

fn parameter_label(
    ui: &mut Ui,
    param: &BlockParam,
    value: Option<Value>,
    palette: &Palette,
    selected: bool,
) -> egui::Response {
    let marker = if selected { "> " } else { "  " };
    let value = value.map_or_else(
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
    // Keep a short parameter together when moving it to the next row, but let a
    // value wider than the whole row wrap without expanding the scroll area.
    let text = WidgetText::from(text).into_galley(
        ui,
        Some(TextWrapMode::Wrap),
        ui.available_width(),
        TextStyle::Body,
    );
    ui.add(Label::new(text))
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
            let next = round_to_catalog_precision(next).clamp(min, max);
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

fn round_to_catalog_precision(value: f64) -> f64 {
    // Round user gestures to six significant digits before editing the session.
    format!("{value:.5e}")
        .parse()
        .expect("formatted f64 parses as f64")
}

fn plugin_details(ui: &mut Ui, name: Option<&str>, id: &str, missing_hint: &str) {
    heading(ui, name.unwrap_or("Plugin missing"));
    ui.weak(id);
    if name.is_none() {
        ui.label("Install this CLAP plugin and restart Fast Forward to restore its sound.");
        ui.weak(missing_hint);
    }
}

fn heading(ui: &mut Ui, text: impl Into<RichText>) {
    ui.label(text.into().strong());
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
