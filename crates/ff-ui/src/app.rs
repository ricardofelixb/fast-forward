use std::{
    env, io,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, mpsc},
    thread,
};

use anyhow::Result;
use egui::{
    Align, Context, Event, FontFamily, FontId, Frame, Key, Label, Layout, Panel, PointerButton,
    Rangef, RawInput, Rect, RichText, ScrollArea, Sense, Stroke, Theme, Ui, Vec2, ViewportBuilder,
    ViewportCommand,
};
use ff_core::{Command, Project, Ticks, Track, TrackKey, TrackKind};
use ff_dsp::MeterFrame;
use ff_engine::{
    HumMode, Reply, Request, SessionHandle, Status, UiKey, UiLink, UiRequest,
    input::{InputState, TrackInputState},
};
use serde_json::Value;

use crate::{
    APP_ID, AppearanceChange, AppearancePaths, AppearanceWatch, Palette,
    drawer::{Drawer, DrawerHeight},
    file_picker::{FilePicker, FilePickerRequest, NativeFilePicker},
    font,
    keys::{self, Action, FileAction, KeyboardMidi},
    live_meters::LiveMeters,
    mixer_view::{Mixer, step_pan},
    motion::Motion,
    param_catalog::{self, ParamSearch},
    patch_panel::{
        self, PatchPanel,
        audio::AudioClipView,
        effects::EffectsPanel,
        pill::{PillReset, PillState},
        return_effects::{Bus, ReturnEffectsPanel},
    },
    patch_picker::{self, PatchPicker},
    piano_roll::{self, Roll},
    plugin_catalog::PluginCatalog,
    prompt::{self, Prompt},
    settings,
    timeline::{self, Selection, Timeline, view::Rows},
    track_list, transport_bar,
};

/// Services supplied by the application hosting the window.
#[derive(Clone, Debug)]
pub struct UiOptions {
    /// Parse a prompt line with the same parser as the CLI.
    pub parse_line: fn(&str) -> Result<Request>,
    /// Receive actions from the live keyboard controller, if present.
    pub controller: Option<UiLink>,
}

/// Run the window on the main thread until the session quits.
///
/// # Errors
/// Returns an error if the window or its renderer cannot start.
pub fn run(handle: SessionHandle, options: UiOptions) -> Result<()> {
    let native = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_app_id(APP_ID)
            .with_inner_size([940.0, 600.0]),
        // egui-winit otherwise swallows Ctrl+V when its text clipboard is empty.
        clipboard_shortcuts: false,
        ..Default::default()
    };
    eframe::run_native(
        "Fast Forward",
        native,
        Box::new(move |cc| {
            let mut app = App::new(&cc.egui_ctx, handle, options);
            if let Some(path) = Drawer::desktop_state_path() {
                app = app.with_drawer_state(path);
            }
            app.follow_desktop(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| anyhow::anyhow!("{error}"))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Focus {
    #[default]
    Arrangement,
    Detail,
    Mixer,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum DetailMode {
    #[default]
    Clip,
    Device,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InfoPanel {
    Help(keys::Help),
    Settings,
}

#[derive(Debug)]
enum Departure {
    Open(Option<String>),
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeaveChoice {
    Check,
    Save,
    Discard,
}

#[derive(Debug)]
struct PendingSave {
    file: Option<String>,
    after: Option<Departure>,
    generation: u64,
}

#[derive(Debug)]
enum PickFor {
    Open(LeaveChoice),
    Save(Option<Departure>),
    ImportAudio {
        track: Option<TrackKey>,
        start: Ticks,
    },
}

#[derive(Debug)]
struct PendingPick {
    generation: u64,
    action: PickFor,
    result: mpsc::Receiver<io::Result<Option<PathBuf>>>,
}

#[derive(Debug)]
struct PendingOpen {
    generation: u64,
    label: String,
    confirm: Option<Departure>,
    resume_prompt: bool,
    result: mpsc::Receiver<Reply>,
}

#[derive(Debug)]
enum StripSelection {
    Track(TrackKey),
    Bus(String),
}

/// The shell shared by the native runner and the display-free harness.
#[derive(Debug)]
pub struct App {
    handle: SessionHandle,
    parse_line: fn(&str) -> Result<Request>,
    controller: Option<mpsc::Receiver<UiRequest>>,
    palette: Palette,
    size: f32,
    title: String,
    message: String,
    error: bool,
    overlay: Option<String>,
    info_panel: Option<InfoPanel>,
    settings: settings::Settings,
    prompt: Prompt,
    param_search: Option<ParamSearch>,
    keyboard_midi: KeyboardMidi,
    sound_form: Option<patch_panel::Form>,
    roll: Roll,
    audio_clip_view: AudioClipView,
    drawer: Drawer,
    detail_mode: DetailMode,
    inactive_detail_height: DrawerHeight,
    mixer_panel: Drawer,
    mixer: Mixer,
    meter_frame: MeterFrame,
    peak_marks: LiveMeters,
    timeline: Timeline,
    header_pills: PillState,
    track_offset: f64,
    arrangement_size: (Vec2, usize),
    last_selected: Option<TrackKey>,
    strip_override: Option<StripSelection>,
    selection_snapshot: Option<(Arc<Project>, u64)>,
    focus: Focus,
    patch_panel: PatchPanel,
    effects_panel: EffectsPanel,
    return_effects: ReturnEffectsPanel,
    pending_pill_reset: Option<PillReset>,
    suppress_pill_click: bool,
    patch_picker: Option<PatchPicker>,
    plugins: PluginCatalog,
    confirm_library_save: Option<patch_panel::LibrarySave>,
    confirm_leave: Option<(Departure, u64)>,
    confirm_ab_save: Option<PendingSave>,
    file_picker: Box<dyn FilePicker>,
    pending_pick: Option<PendingPick>,
    pending_open: Option<PendingOpen>,
    appearance: Option<(AppearanceWatch, mpsc::Receiver<AppearanceChange>)>,
    motion: Option<Motion>,
}

impl Drop for App {
    fn drop(&mut self) {
        self.effects_panel.clear_watch(&self.handle);
    }
}

impl App {
    /// Start a shell with the fallback appearance, observing this live session.
    pub fn new(ctx: &Context, handle: SessionHandle, options: UiOptions) -> Self {
        let repaint = ctx.clone();
        handle.subscribe(move |_| repaint.request_repaint());
        let mut app = Self {
            handle,
            parse_line: options.parse_line,
            controller: None,
            palette: Palette::default(),
            size: 12.0,
            title: String::new(),
            message: String::new(),
            error: false,
            overlay: None,
            info_panel: None,
            settings: settings::Settings::default(),
            prompt: Prompt::default(),
            param_search: None,
            keyboard_midi: KeyboardMidi::default(),
            sound_form: None,
            roll: Roll::default(),
            audio_clip_view: AudioClipView::default(),
            drawer: Drawer::detail(),
            detail_mode: DetailMode::default(),
            inactive_detail_height: DrawerHeight::new(236.0),
            mixer_panel: Drawer::mixer(),
            mixer: Mixer::default(),
            meter_frame: MeterFrame::default(),
            peak_marks: LiveMeters::default(),
            timeline: Timeline::default(),
            header_pills: PillState::default(),
            track_offset: 0.0,
            arrangement_size: (Vec2::ZERO, 0),
            last_selected: None,
            strip_override: None,
            selection_snapshot: None,
            focus: Focus::default(),
            patch_panel: PatchPanel::default(),
            effects_panel: EffectsPanel::default(),
            return_effects: ReturnEffectsPanel::default(),
            pending_pill_reset: None,
            suppress_pill_click: false,
            patch_picker: None,
            plugins: PluginCatalog::default(),
            confirm_library_save: None,
            confirm_leave: None,
            confirm_ab_save: None,
            file_picker: Box::new(NativeFilePicker),
            pending_pick: None,
            pending_open: None,
            appearance: None,
            motion: None,
        };
        if let Some(link) = options.controller {
            let repaint = ctx.clone();
            app = app.with_controller(link.attach(Box::new(move || repaint.request_repaint())));
        }
        app.style(ctx);
        app
    }

    /// Receive controller actions in the window's input pass.
    #[must_use]
    pub fn with_controller(mut self, receiver: mpsc::Receiver<UiRequest>) -> Self {
        self.controller = Some(receiver);
        self
    }

    /// Use a caller-supplied file picker instead of the system dialog.
    #[must_use]
    pub fn with_file_picker(mut self, picker: impl FilePicker + 'static) -> Self {
        self.file_picker = Box::new(picker);
        self
    }

    /// Persist the Clip height at `path`, and Device and Mixer heights with `.device` and
    /// `.mixer` appended to `path`. Neither panel's visibility is restored.
    #[must_use]
    pub fn with_drawer_state(mut self, path: PathBuf) -> Self {
        let suffixed = |suffix: &str| {
            let mut entry = path.as_os_str().to_owned();
            entry.push(suffix);
            PathBuf::from(entry)
        };
        self.mixer_panel.size.load(suffixed(".mixer"));
        let (active, inactive) = (&mut self.drawer.size, &mut self.inactive_detail_height);
        let (clip, device) = match self.detail_mode {
            DetailMode::Clip => (active, inactive),
            DetailMode::Device => (inactive, active),
        };
        device.load(suffixed(".device"));
        clip.load(path);
        self
    }

    /// Replace the window's palette and apply it to the egui context.
    pub fn set_palette(&mut self, ctx: &Context, palette: Palette) {
        self.palette = palette;
        self.style(ctx);
        ctx.request_repaint();
    }

    /// Enable the outside-edit and recording cues, or clear them immediately.
    pub fn set_motion_enabled(&mut self, enabled: bool) {
        if enabled {
            self.motion.get_or_insert_with(Motion::default);
        } else {
            self.motion = None;
        }
    }

    fn follow_desktop(&mut self, ctx: &Context) {
        if let Some(home) = env::var_os("HOME") {
            let paths = AppearancePaths::in_home(Path::new(&home));
            let (send, receive) = mpsc::channel();
            let repaint = ctx.clone();
            let watch = AppearanceWatch::start(paths.clone(), move |change| {
                if send.send(change).is_ok() {
                    repaint.request_repaint();
                }
            });
            let (palette, size) = if let Ok((watch, palette, size)) = watch {
                self.set_motion_enabled(watch.initial_motion());
                self.appearance = Some((watch, receive));
                (palette, size)
            } else {
                self.set_motion_enabled(paths.motion_enabled());
                paths.read()
            };
            self.size = size;
            self.set_palette(ctx, palette);
        }
        ctx.set_fonts(font::matched_fonts());
    }

    fn style(&self, ctx: &Context) {
        let visuals = self.palette.visuals();
        ctx.set_theme(if visuals.dark_mode {
            Theme::Dark
        } else {
            Theme::Light
        });
        ctx.set_visuals(visuals);
        ctx.all_styles_mut(|style| {
            for font in style.text_styles.values_mut() {
                *font = FontId::new(self.size, FontFamily::Monospace);
            }
            style.spacing.interact_size.y = self.size + 6.0;
            style.spacing.scroll.floating = false;
        });
    }

    fn update_appearance(&mut self, ctx: &Context) {
        let mut restyle = false;
        while let Some(change) = self
            .appearance
            .as_ref()
            .and_then(|(_, changes)| changes.try_recv().ok())
        {
            match change {
                AppearanceChange::Palette(palette) => {
                    self.palette = palette;
                    restyle = true;
                }
                AppearanceChange::Size(size) => {
                    self.size = size;
                    restyle = true;
                }
                AppearanceChange::Fonts(fonts) => ctx.set_fonts(fonts),
                AppearanceChange::Motion(enabled) => self.set_motion_enabled(enabled),
            }
        }
        if restyle {
            self.style(ctx);
        }
    }

    fn logic(&mut self, ctx: &Context) {
        self.update_appearance(ctx);
        self.finish_open();
        self.finish_pick(ctx);
        if self.handle.is_quitting() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else if ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if self.pending_pick.is_none()
                && self.pending_open.is_none()
                && self.confirm_leave.is_none()
                && self.confirm_ab_save.is_none()
            {
                self.info_panel = None;
                self.prompt.active = false;
                self.param_search = None;
                self.sound_form = None;
                self.confirm_library_save = None;
                self.request_leave(ctx, Departure::Quit);
            }
            if self.handle.is_quitting() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    /// Draw a frame from the live session and dispatch its input.
    pub fn show(&mut self, ui: &mut Ui) {
        self.logic(ui.ctx());
        self.draw(ui, SessionHandle::meters_into);
    }

    /// Draw a frame with a caller-supplied meter reading instead of sampling the session.
    pub fn show_with_meter_reading(&mut self, ui: &mut Ui, read: impl FnOnce(&mut MeterFrame)) {
        self.logic(ui.ctx());
        self.draw(ui, |_, frame| read(frame));
    }

    fn draw(&mut self, ui: &mut Ui, read: impl FnOnce(&SessionHandle, &mut MeterFrame)) {
        self.suppress_pill_click = false;
        let ctx = ui.ctx().clone();
        if let Some(motion) = &mut self.motion {
            motion.frame(ctx.input(|input| input.time));
        }
        let (project, generation) = self.frame_snapshot(&ctx);
        let status = self.frame_status();
        let bar_height = self.size + 16.0;
        let body_height = (ui.available_height() - 2.0 * bar_height).max(0.0);
        if self.pending_open.is_none()
            && let Some(picker) = &mut self.patch_picker
        {
            picker.poll_presets(&ctx, &project, &self.handle);
        }
        self.input(&ctx, &project, &status, generation, body_height);
        // A focused roll already consumed note-copy shortcuts. Let widgets
        // handle the remaining copy and cut shortcuts, including in overlays.
        keys::forward_text_copy_or_cut(&ctx);
        // Capture the generation before reading live track status so a route
        // edit cannot apply to a replacement project with the same IDs.
        let (before_status, generation) = self.handle.snapshot_with_generation();
        let status = self.frame_status();
        let (project, project_generation) = self.frame_snapshot(&ctx);
        self.timeline.params.sync(&project, project_generation);
        // If a publication raced the status read, let its wakeup deliver a matched pair.
        let status_matches = Arc::ptr_eq(&before_status, &project);
        if let Some(motion) = self.motion.as_mut().filter(|_| status_matches) {
            motion.observe(Arc::clone(&project), &status);
        }
        let title = format!(
            "Fast Forward — {}{}",
            project.name(),
            if status.dirty { "*" } else { "" }
        );
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        read(&self.handle, &mut self.meter_frame);
        let meter_repaint = self
            .peak_marks
            .update(&self.meter_frame, ctx.input(|input| input.time));
        if status.transport.playing {
            ctx.request_repaint();
        } else if let Some(delay) = meter_repaint {
            ctx.request_repaint_after(delay);
        }

        self.top_bars(ui, &status, &project, generation, bar_height);
        self.bottom_bar(ui, &status, bar_height);
        let char_width =
            ui.fonts_mut(|fonts| fonts.glyph_width(&FontId::monospace(self.size), 'M'));
        let track_width = char_width * 36.0 + 16.0;
        let body_height = ui.available_height();
        self.body(ui, &project, &status, generation, track_width, char_width);
        if self.pending_open.is_some() {
            return;
        }
        self.draw_param_search(&ctx, &project, project_generation);
        if let Some(picker) = &mut self.patch_picker
            && let Some(decision) = picker.draw(
                &ctx,
                &project,
                &self.palette,
                char_width,
                body_height,
                &self.prompt,
            )
        {
            self.picker_decision(decision);
            ctx.request_repaint();
        }
        if let Some(InfoPanel::Help(help)) = &mut self.info_panel {
            // Keep pane input blocked for the frame that dismisses help.
            if help.show(&ctx, char_width, self.palette.accent()) {
                self.info_panel = None;
                ctx.request_repaint();
            }
        } else if self.info_panel == Some(InfoPanel::Settings) {
            let project = status_matches.then_some(&*project);
            self.show_settings(&ctx, &status, project, generation, char_width);
        } else if let Some(text) = &self.overlay {
            egui::Window::new("Command output")
                .collapsible(false)
                .resizable(false)
                .default_width(track_width)
                .show(&ctx, |ui| {
                    ScrollArea::vertical()
                        .max_height(350.0)
                        .show(ui, |ui| ui.label(text));
                });
        }
        if self.handle.is_quitting() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn frame_status(&self) -> Status {
        // A live status request queues behind Open on the session owner.
        if self.pending_open.is_some() {
            self.handle.snapshot_with_status().2
        } else {
            self.handle.status()
        }
    }

    fn top_bars(
        &mut self,
        ui: &mut Ui,
        status: &Status,
        project: &Project,
        generation: u64,
        height: f32,
    ) {
        let recording_colour = self.motion.as_mut().map_or(self.palette.red, |motion| {
            motion.recording_colour(ui.ctx(), status.recording, &self.palette)
        });
        Panel::top("transport").exact_size(height).show(ui, |ui| {
            transport_bar::draw_with_recording_colour(
                ui,
                status,
                self.peak_marks.view(&self.meter_frame),
                &self.palette,
                recording_colour,
                self.keyboard_midi.octave(),
                project.scale(),
            );
        });
        if let Some(ab) = &status.ab {
            let can_finish = self.confirm_ab_save.is_none()
                && self.confirm_leave.is_none()
                && self.pending_pick.is_none()
                && self.pending_open.is_none();
            Panel::top("ab-audition")
                .resizable(false)
                .min_size(0.0)
                .show(ui, |ui| {
                    if let Some(command) = transport_bar::draw_ab(ui, ab, can_finish) {
                        self.execute_with_message(command.into(), None, Some(generation));
                    }
                });
        }
    }

    fn bottom_bar(&mut self, ui: &mut Ui, status: &Status, height: f32) {
        let panel = Panel::bottom("status");
        if self.confirm_ab_save.is_some() {
            panel
                .resizable(false)
                .min_size(0.0)
                .show(ui, |ui| self.ab_save_prompt(ui));
        } else {
            panel
                .exact_size(height)
                .show(ui, |ui| self.status_line(ui, status));
        }
    }

    fn draw_param_search(&mut self, ctx: &Context, project: &Project, generation: u64) {
        if let Some(search) = &mut self.param_search
            && let Some(choice) = search.draw(ctx, project, generation, &self.prompt)
        {
            if let param_catalog::Choice::Select(target) = choice
                && let Ok(track) = project.track(&search.track)
            {
                self.timeline.show_target(track.key(), target);
            }
            self.param_search = None;
            ctx.memory_mut(egui::Memory::stop_text_input);
            ctx.request_repaint();
        }
    }

    fn show_settings(
        &mut self,
        ctx: &Context,
        status: &Status,
        project: Option<&Project>,
        generation: u64,
        char_width: f32,
    ) {
        // Wait for a frame whose status matches the project the picker lists.
        let Some(project) = project else { return };
        // Keep the panes blocked for the whole frame that handles Escape.
        if self.settings.show(
            ctx,
            status,
            (project, generation),
            &self.palette,
            char_width,
            |command| {
                match command {
                    Command::TrackInput { .. } => self
                        .handle
                        .execute_in_generation(command.into(), generation),
                    _ => self.handle.execute(command.into()),
                }
                .result
            },
        ) {
            self.info_panel = None;
            ctx.request_repaint();
        }
    }

    fn body(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        status: &Status,
        generation: u64,
        track_width: f32,
        char_width: f32,
    ) {
        let armed = status.armed.as_deref();
        let selected = self.selected_index(project, armed);
        let track = selected.map(|index| &project.tracks()[index]);
        let (mixer_limits, detail_limits) = self.drawer_limits(ui.ctx(), ui.available_height());
        if self.mixer_panel.open {
            let enabled = self.pane_input_enabled();
            let selected = self.selected_strip(project, armed);
            let input = self
                .mixer_panel
                .show(ui, &self.palette, enabled, mixer_limits, |ui| {
                    if !enabled {
                        ui.disable();
                    }
                    self.mixer.draw(
                        ui,
                        project,
                        self.peak_marks.view(&self.meter_frame),
                        &self.palette,
                        char_width,
                        (selected, self.focus == Focus::Mixer),
                    )
                });
            if let Some(id) = input.clear_peak {
                self.peak_marks.clear_hold(&id, &self.meter_frame);
                ui.ctx().request_repaint();
            }
            if let Some(id) = input.selected {
                self.select_strip(project, &id);
                // Opening Detail on a control click can move the control before the second click.
                if input.inspect {
                    self.open_detail(DetailMode::Device);
                }
                self.focus = Focus::Mixer;
                for command in input.commands {
                    self.execute(command.into());
                }
                ui.ctx().request_repaint();
            }
        }
        if self.drawer.open {
            self.draw_detail(
                ui,
                project,
                status,
                generation,
                track,
                char_width,
                detail_limits,
            );
        } else {
            self.patch_panel.cancel_drag();
            self.effects_panel.hide(ui.ctx(), &self.handle);
            self.return_effects.hide(ui.ctx());
            self.audio_clip_view.cancel_drag();
        }
        self.arrangement(ui, project, status, generation, track_width, char_width);
    }

    fn drawer_limits(&self, ctx: &Context, height: f32) -> (Rangef, Rangef) {
        self.mixer_panel
            .limits(&self.drawer, ctx, height.max(0.0), self.size + 6.0)
    }

    fn detail_device_open(&self) -> bool {
        self.drawer.open && self.detail_mode == DetailMode::Device
    }

    fn detail_device_focused(&self) -> bool {
        self.focus == Focus::Detail && self.detail_device_open()
    }

    fn close_detail(&mut self) {
        self.drawer.close();
        self.patch_panel.cancel_drag();
        self.roll.cancel_drag();
        self.audio_clip_view.cancel_drag();
        if self.focus == Focus::Detail {
            self.focus = Focus::Arrangement;
        }
    }

    fn open_detail(&mut self, mode: DetailMode) {
        if self.detail_mode != mode {
            self.drawer.switch_height(&mut self.inactive_detail_height);
            self.detail_mode = mode;
        }
        self.drawer.open = true;
    }

    fn toggle_detail_mode(&mut self, project: &Project) {
        let mode = match (self.drawer.open, self.detail_mode) {
            (true, DetailMode::Clip) => DetailMode::Device,
            (true, DetailMode::Device) => DetailMode::Clip,
            (false, mode) => mode,
        };
        self.open_detail(mode);
        self.patch_panel.cancel_drag();
        self.roll.cancel_drag();
        self.audio_clip_view.cancel_drag();
        if self.detail_device_focused() && self.inspected_bus(project).is_none() {
            self.patch_panel.enter();
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "detail drawer dispatches clip and device views with current frame state"
    )]
    fn draw_detail(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        status: &Status,
        generation: u64,
        track: Option<&Arc<Track>>,
        char_width: f32,
        limits: Rangef,
    ) {
        let enabled = self.pane_input_enabled();
        let track_ref = track.map(AsRef::as_ref);
        let peak = track_ref.map_or(0.0, |track| {
            let [left, right] = self.meter_frame.level(track.id());
            left.max(right)
        });
        let mode = self.detail_mode;
        let focused = self.focus == Focus::Detail;
        let roll_track_key = track
            .filter(|track| track.kind() == TrackKind::Notes)
            .map(|track| track.key());
        let bus = self.inspected_bus(project);
        let roll_target = track
            .filter(|track| track.kind() == TrackKind::Notes)
            .map(|track| self.roll_target(track, project));
        let cursor_beat = self.timeline.cursor_beat();
        let audio_clip = track_ref
            .filter(|track| track.kind() == TrackKind::Audio)
            .and_then(|track| self.timeline.chosen_clip(track));
        let frame = patch_panel::Frame {
            status,
            handle: &self.handle,
            plugins: &self.plugins,
            audio_clip,
            generation,
            peak,
            motion: self.motion.is_some(),
            meters: &self.meter_frame,
        };
        let palette = &self.palette;
        let patch_panel = &mut self.patch_panel;
        let effects_panel = &mut self.effects_panel;
        let return_effects = &mut self.return_effects;
        let audio_clip_view = &mut self.audio_clip_view;
        let roll = &mut self.roll;
        let mut outcome = DetailOutcome::default();
        self.drawer.show(ui, palette, enabled, limits, |ui| {
            let body_rect = ui.available_rect_before_wrap();
            match mode {
                DetailMode::Clip => {
                    patch_panel.cancel_drag();
                    effects_panel.hide(ui.ctx(), frame.handle);
                    return_effects.hide(ui.ctx());
                    draw_clip_detail(
                        ui,
                        body_rect,
                        project.tempo(),
                        status,
                        generation,
                        char_width,
                        enabled,
                        focused,
                        bus,
                        track_ref,
                        roll_target,
                        cursor_beat,
                        palette,
                        &frame,
                        audio_clip_view,
                        roll,
                        &mut outcome,
                    );
                }
                DetailMode::Device => {
                    roll.cancel_drag();
                    audio_clip_view.cancel_drag();
                    draw_device_detail(
                        ui,
                        project,
                        enabled,
                        focused,
                        bus,
                        track_ref,
                        palette,
                        &frame,
                        patch_panel,
                        effects_panel,
                        return_effects,
                        &mut outcome,
                    );
                }
            }
            if focused || outcome.focus_detail {
                piano_roll::outline(ui, body_rect, palette);
            }
        });

        self.apply_detail_outcome(ui, project, roll_track_key, outcome);
    }

    fn apply_detail_outcome(
        &mut self,
        ui: &Ui,
        project: &Project,
        roll_track_key: Option<TrackKey>,
        outcome: DetailOutcome,
    ) {
        if let Some(next) = outcome.switch_mode {
            if self.detail_mode != next {
                self.open_detail(next);
                self.patch_panel.cancel_drag();
                self.roll.cancel_drag();
                self.audio_clip_view.cancel_drag();
                if next == DetailMode::Device && self.inspected_bus(project).is_none() {
                    self.patch_panel.enter();
                }
            }
            self.focus = Focus::Detail;
            ui.ctx().request_repaint();
        }
        if outcome.focus_detail && self.focus != Focus::Detail {
            self.focus = Focus::Detail;
            ui.ctx().request_repaint();
        }
        if let Some(edit) = outcome.effect_edit {
            self.apply_patch_edit(edit);
            ui.ctx().request_repaint();
        }
        if let Some(edit) = outcome.patch_edit {
            self.apply_patch_edit(edit);
            ui.ctx().request_repaint();
        }
        if !matches!(outcome.roll_edit, Ok(None)) {
            self.apply_roll(roll_track_key, outcome.roll_edit, None);
            ui.ctx().request_repaint();
        }
    }

    fn pane_input_enabled(&self) -> bool {
        !(self.prompt.active
            || self.param_search.is_some()
            || self.confirm_library_save.is_some()
            || self.confirm_leave.is_some()
            || self.confirm_ab_save.is_some()
            || self.pending_pick.is_some()
            || self.pending_open.is_some()
            || self.overlay.is_some()
            || self.info_panel.is_some()
            || self.patch_panel.pending.is_some()
            || self.patch_picker.is_some())
    }

    fn apply_header_click(
        &mut self,
        ui: &Ui,
        click: Option<track_list::Click<'_>>,
        project: &Project,
        status: &Status,
        generation: u64,
    ) {
        match click {
            Some(track_list::Click::Select(id))
                if self.pending_open.is_none()
                    && self.info_panel.is_none()
                    && self.confirm_library_save.is_none()
                    && self.patch_panel.pending.is_none()
                    && self.patch_picker.is_none()
                    && self.param_search.is_none() =>
            {
                self.focus = Focus::Arrangement;
                self.timeline.clear_selection();
                self.select_track(id);
            }
            Some(track_list::Click::SelectBus { bus, inspect }) if self.pane_input_enabled() => {
                self.select_strip(project, bus.id());
                if inspect {
                    self.open_detail(DetailMode::Device);
                }
                self.timeline.clear_selection();
                self.focus = Focus::Arrangement;
            }
            Some(track_list::Click::Prompt(edit)) if self.pane_input_enabled() => {
                self.apply_patch_edit(edit);
            }
            Some(track_list::Click::Edit(command)) if self.pane_input_enabled() => {
                self.execute_with_message(command.into(), None, Some(generation));
            }
            Some(track_list::Click::ToggleHum(track)) if self.pane_input_enabled() => {
                self.toggle_hum(track, status, generation);
            }
            _ => return,
        }
        ui.ctx().request_repaint();
    }

    fn arrangement(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        status: &Status,
        generation: u64,
        width: f32,
        char_width: f32,
    ) {
        let selected = self.selected_index(project, status.armed.as_deref());
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(self.palette.background))
            .show(ui, |ui| {
                let preferred = timeline::preferred_row_height(ui.spacing().interact_size.y);
                let arrangement_pane = ui.max_rect();
                let (list, timeline_pane) = arrangement_pane.split_left_right_at_x(
                    arrangement_pane.left() + width.min(ui.available_width()),
                );
                let buses = track_list::BusRows::new(list, preferred, project.returns().len());
                let pane = arrangement_pane.with_max_y(buses.top());
                let track_rows = list.with_max_y(buses.top());
                let lanes = timeline_pane.with_max_y(buses.top());
                let height = lanes.height();
                self.timeline.layout(lanes, char_width);
                let mut rows = self.timeline.rows(ui, height, preferred);
                let scroll = if self.pane_input_enabled() && ui.rect_contains_pointer(pane) {
                    let scroll = self.timeline.wheel(ui, lanes, rows);
                    rows = self.timeline.rows(ui, height, preferred);
                    scroll
                } else {
                    0.0
                };

                let tracks = project.tracks();
                let selected_id = selected.map(|index| tracks[index].id());
                // Row zoom changes capacity, but doesn't resize the arrangement.
                let size = (
                    ui.ctx().content_rect().size(),
                    rows.unscaled().count(height),
                );
                let visible = self.track_window(
                    size,
                    rows.count(height),
                    selected.map(|index| tracks[index].key()),
                    selected,
                    tracks.len(),
                    scroll,
                );
                let clip = selected.and_then(|index| self.timeline.chosen_clip(&tracks[index]));
                let selection = selected
                    .filter(|index| visible.contains(index))
                    .map(|index| Selection {
                        lane: index - visible.start,
                        clip,
                    });
                let tracks = &tracks[visible.clone()];
                let strip = self.selected_strip(project, status.armed.as_deref());
                let mut paint = track_list::Paint {
                    rows,
                    palette: &self.palette,
                    char_width,
                    interactive: self.pane_input_enabled(),
                    pills: &mut self.header_pills,
                    generation,
                    recording: status.armed.as_deref().filter(|_| status.recording),
                    hum: &status.hum,
                    meter_frame: &self.meter_frame,
                    peak_marks: &self.peak_marks,
                };
                let header_click = track_list::draw(
                    ui,
                    track_rows,
                    visible,
                    project,
                    selected_id,
                    &self.timeline.header(clip),
                    &mut paint,
                );
                let bus_click = paint.buses(ui, buses, project, strip);
                self.apply_header_click(
                    ui,
                    bus_click.or(header_click),
                    project,
                    status,
                    generation,
                );
                let hover = self.timeline_pointer(ui, lanes, rows, tracks, project, generation);
                self.timeline.draw(
                    ui,
                    lanes,
                    rows,
                    tracks,
                    selection,
                    timeline::PaintState {
                        handle: &self.handle,
                        status,
                        project,
                        palette: &self.palette,
                        effects: if self.timeline.in_automation_mode() {
                            self.plugins.effects(&self.handle)
                        } else {
                            &[]
                        },
                        motion: self.motion.as_ref(),
                        hover,
                    },
                );
                if self.focus == Focus::Arrangement {
                    piano_roll::outline(ui, arrangement_pane, &self.palette);
                }
            });
    }

    fn timeline_pointer(
        &mut self,
        ui: &Ui,
        lanes: Rect,
        rows: Rows,
        tracks: &[Arc<Track>],
        project: &Project,
        generation: u64,
    ) -> Option<egui::Pos2> {
        if !self.pane_input_enabled() || !lanes.is_positive() {
            self.timeline.cancel_drag();
            return None;
        }
        let response = ui.interact(
            lanes,
            ui.scope_id().with("timeline"),
            Sense::click_and_drag(),
        );
        let result = self.timeline.pointer(&response, rows, tracks, project);
        if !matches!(result, Ok(None)) {
            self.apply_timeline(ui.ctx(), result, generation);
            ui.ctx().request_repaint();
        }
        response.hover_pos()
    }

    fn track_window(
        &mut self,
        size: (Vec2, usize),
        lane_count: usize,
        selected_key: Option<TrackKey>,
        selected: Option<usize>,
        track_count: usize,
        scroll: f64,
    ) -> Range<usize> {
        let selection_changed = self.last_selected != selected_key;
        self.last_selected = selected_key;
        if lane_count > 0
            && (selection_changed || size != self.arrangement_size)
            && let Some(index) = selected
        {
            self.track_offset = self
                .track_offset
                .clamp((index + 1).saturating_sub(lane_count) as f64, index as f64);
        }
        self.arrangement_size = size;
        self.track_offset =
            (self.track_offset + scroll).clamp(0.0, track_count.saturating_sub(lane_count) as f64);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the rounded offset is clamped to the track indices"
        )]
        let first = self.track_offset.round() as usize;
        first..(first + lane_count).min(track_count)
    }

    fn status_line(&mut self, ui: &mut Ui, status: &Status) {
        ui.horizontal_centered(|ui| {
            if self.prompt.active {
                let form = self.sound_form.as_ref();
                let label = ui.label(form.map_or(":", patch_panel::Form::title));
                let width = ui.available_width() * if self.error { 0.5 } else { 1.0 };
                let line = self.prompt.draw(ui, width, form.map(|_| label.id));
                if let (Some(form), Some(line)) = (form, line) {
                    match form.submit(&self.handle.snapshot(), line) {
                        Ok(edit) => {
                            if self.apply_patch_edit(edit) {
                                self.prompt.active = false;
                                self.sound_form = None;
                            }
                        }
                        Err(error) => self.fail(error),
                    }
                } else if let Some(result) = line.map(|line| prompt::parse(line, self.parse_line)) {
                    match result {
                        Ok(Request::Command(Command::Save { file })) if status.ab.is_some() => {
                            self.prompt.active = false;
                            let generation = self
                                .prompt
                                .generation
                                .unwrap_or_else(|| self.handle.snapshot_with_generation().1);
                            self.save(ui.ctx(), file, None, generation);
                        }
                        Ok(Request::Command(command @ Command::Open { .. })) => {
                            let generation = self
                                .prompt
                                .generation
                                .unwrap_or_else(|| self.handle.snapshot_with_generation().1);
                            self.start_open(ui.ctx(), command, generation, None);
                        }
                        Ok(request) => {
                            if self
                                .execute_with_message(request, None, self.prompt.generation)
                                .is_some()
                            {
                                self.prompt.active = false;
                            }
                        }
                        Err(error) => self.fail(error.to_string()),
                    }
                }
                if self.error {
                    ui.add(
                        Label::new(RichText::new(&self.message).color(self.palette.red)).truncate(),
                    );
                }
                return;
            }
            if self.confirm_leave.is_some() {
                ui.add(Label::new("Unsaved changes:").truncate());
                let (save_hint, discard_hint) = if self.keyboard_midi.octave().is_some() {
                    ("Save the project", "Discard unsaved changes")
                } else {
                    ("S", "D")
                };
                if ui.button("Save").on_hover_text(save_hint).clicked() {
                    self.answer_leave(ui.ctx(), LeaveChoice::Save);
                } else if ui.button("Discard").on_hover_text(discard_hint).clicked() {
                    self.answer_leave(ui.ctx(), LeaveChoice::Discard);
                } else if ui.button("Cancel").on_hover_text("Esc").clicked() {
                    self.confirm_leave = None;
                }
                return;
            }
            if let Some(save) = &self.confirm_library_save {
                ui.add(Label::new(format!("Replace library {}?", save.name)).truncate());
                if ui.button("Replace").on_hover_text("Y").clicked() {
                    self.answer_library_save(true);
                } else if ui.button("Rename").clicked() {
                    self.answer_library_save(false);
                } else if ui.button("Cancel").on_hover_text("Esc").clicked() {
                    self.confirm_library_save = None;
                }
                return;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(format!("rev {}  ? for keys", status.revision));
                let question = self
                    .patch_panel
                    .pending
                    .as_ref()
                    .map(patch_panel::FactoryEdit::question);
                let question = self
                    .pending_open
                    .as_ref()
                    .map(|open| open.label.as_str())
                    .or(question.as_deref())
                    .or_else(|| self.patch_picker.as_ref()?.deletion_question());
                let mut label = RichText::new(question.unwrap_or(&self.message));
                if self.error && question.is_none() {
                    label = label.color(self.palette.red);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(label).truncate());
                });
            });
        });
    }

    fn input(
        &mut self,
        ctx: &Context,
        project: &Project,
        status: &Status,
        generation: u64,
        body_height: f32,
    ) {
        let editor = self.pane_input_enabled();
        if self.pending_open.is_none() && keys::ab_switch_pressed(ctx) && status.ab.is_some() {
            self.execute_with_message(
                Command::AbSwitch { side: None }.into(),
                None,
                Some(generation),
            );
        }
        if !editor {
            self.header_pills.cancel_drag();
        }
        self.keyboard_midi
            .input(ctx, &self.handle, editor, self.detail_device_focused());
        if self.pending_open.is_some()
            || self.modal_or_drag_input(ctx, project, generation)
            || self.effects_input(ctx, project)
        {
            return;
        }
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::SHIFT, Key::Tab)) {
            self.toggle_detail_mode(project);
        } else if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Tab)) {
            self.next_pane(project, status.armed.as_deref());
        }
        if self.detail_device_focused()
            && self.inspected_bus(project).is_none()
            && self.patch_keys(ctx)
        {
            return;
        }
        self.cursor_keys(ctx, status.armed.as_deref());
        if !self.prompt.active && self.pending_pick.is_none() {
            self.shortcut_input(ctx, project, status, generation, body_height);
        }
    }

    fn shortcut_input(
        &mut self,
        ctx: &Context,
        project: &Project,
        status: &Status,
        generation: u64,
        body_height: f32,
    ) {
        let selected = self.selected_index(project, status.armed.as_deref());
        let track = selected.map(|index| &project.tracks()[index]);
        match keys::pressed(ctx) {
            Some(Action::Run(name, args)) => self.command(name, args),
            Some(Action::Toggle(on, off, enabled)) => {
                self.command(if enabled(status) { off } else { on }, &[]);
            }
            Some(Action::Move(delta)) => {
                let next = selected.map_or(Some(0), |index| {
                    index.checked_add_signed(isize::from(delta))
                });
                if let Some(track) = next.and_then(|index| project.tracks().get(index)) {
                    self.select_track(track.id());
                }
            }
            Some(Action::Reorder(delta)) => self.nudge_track(project, selected, delta, generation),
            Some(Action::Track(name)) => {
                if let Some(track) = track {
                    self.command(name, &[track.id()]);
                }
            }
            Some(Action::Hum) => self.toggle_selected_hum(),
            Some(Action::Solo) => {
                if let Some(track) = track {
                    self.execute(
                        Command::TrackSolo {
                            track: track.id().to_owned(),
                            on: None,
                        }
                        .into(),
                    );
                }
            }
            Some(Action::Pan(delta)) => {
                if let Some(track) = track {
                    self.execute(
                        Command::TrackPan {
                            track: track.id().to_owned(),
                            pan: step_pan(track.pan(), delta),
                        }
                        .into(),
                    );
                }
            }
            Some(Action::Volume(delta)) => {
                if let Some(track) = track {
                    self.command(
                        "track volume",
                        &[track.id(), &(track.volume_db() + delta).to_string()],
                    );
                }
            }
            Some(Action::Rename) => {
                if let Some(track) = track {
                    self.error = false;
                    self.prompt.open(
                        &format!("track rename {}", track.id()),
                        None,
                        Some(generation),
                    );
                }
            }
            Some(Action::Prompt(prefix)) => self.open_prompt(prefix),
            Some(Action::File(action)) => self.file_action(ctx, action),
            Some(Action::Help) => self.open_help(),
            Some(Action::PatchPanel) => {
                if self.drawer.open {
                    self.close_detail();
                } else {
                    self.open_detail(DetailMode::Device);
                }
            }
            Some(Action::TrackEffects) => self.focus_effects(project),
            Some(Action::Mixer) => self.toggle_mixer(),
            Some(Action::PatchPicker) => self.open_patch_picker(project, status.armed.as_deref()),
            Some(Action::ResizeDrawer(direction)) => {
                let (mixer, detail) = self.drawer_limits(ctx, body_height);
                if self.focus == Focus::Mixer || !self.drawer.open {
                    self.mixer_panel.nudge(direction, mixer);
                } else {
                    self.drawer.nudge(direction, detail);
                }
            }
            Some(Action::Escape) if self.focus == Focus::Detail => {
                self.close_detail();
            }
            Some(Action::Escape) if self.focus == Focus::Mixer => {
                self.toggle_mixer();
            }
            Some(Action::Escape) => self.timeline.escape(),
            None => {}
        }
    }

    fn inspected_bus<'a>(&self, project: &'a Project) -> Option<Bus<'a>> {
        match &self.strip_override {
            Some(StripSelection::Bus(id)) => Bus::find(project, id),
            _ => None,
        }
    }

    fn effects_input(&mut self, ctx: &Context, project: &Project) -> bool {
        if !self.detail_device_open() {
            return false;
        }
        let active = if self.inspected_bus(project).is_some() {
            self.return_effects.keyboard(ctx)
        } else {
            self.effects_panel.keyboard(ctx)
        };
        if !active {
            return false;
        }
        if let Some(Action::Run(name, args)) = keys::history_pressed(ctx) {
            self.command(name, args);
        }
        true
    }

    fn focus_effects(&mut self, project: &Project) {
        self.open_detail(DetailMode::Device);
        if self.inspected_bus(project).is_some() {
            self.return_effects.focus();
        } else {
            self.effects_panel.focus();
        }
    }

    fn open_help(&mut self) {
        use keys::HelpContext;
        let context = match self.focus {
            Focus::Arrangement if self.timeline.in_automation_mode() => HelpContext::Automation,
            Focus::Arrangement => HelpContext::Arrangement,
            Focus::Detail if self.detail_mode == DetailMode::Device => HelpContext::Patch,
            Focus::Detail => HelpContext::Roll,
            Focus::Mixer => HelpContext::Mixer,
        };
        self.info_panel = Some(InfoPanel::Help(keys::Help::new(context)));
    }

    fn nudge_track(
        &mut self,
        project: &Project,
        selected: Option<usize>,
        delta: i8,
        generation: u64,
    ) {
        if let Some(from) = selected
            && let Some(to) = from.checked_add_signed(isize::from(delta))
            && to < project.tracks().len()
        {
            let command = Command::TrackMove {
                track: project.tracks()[from].id().to_owned(),
                position: to + 1,
            };
            self.execute_with_message(command.into(), None, Some(generation));
        }
    }

    fn modal_or_drag_input(&mut self, ctx: &Context, project: &Project, generation: u64) -> bool {
        let escape = ctx.input(|input| input.key_pressed(Key::Escape));
        if escape
            && (self.header_pills.cancel_drag()
                || self.timeline.cancel_drag()
                || self.patch_panel.cancel_drag()
                || self.audio_clip_view.cancel_drag())
        {
            return true;
        }
        if self.info_panel.is_some() {
            return true;
        }
        if self.pending_pick.is_some() || self.param_search.is_some() {
            return true;
        }
        if self.prompt.active && self.check_pending_pill_reset(ctx) {
            return true;
        }
        if self.prompt.active
            || self.confirm_leave.is_some()
            || self.confirm_ab_save.is_some()
            || self.overlay.is_some()
        {
            self.overlay_input(ctx);
            return true;
        }
        self.pending_pill_reset = None;
        if self.confirm_library_save.is_some() {
            match keys::patch_answer(ctx) {
                Some(true) => self.answer_library_save(true),
                Some(false) => self.confirm_library_save = None,
                None => {}
            }
            return true;
        }
        if self.patch_panel.pending.is_some() {
            self.answer_factory_edit(ctx);
            return true;
        }
        if self.patch_picker.is_some() {
            while let Some(decision) = self
                .patch_picker
                .as_mut()
                .and_then(|picker| picker.input(ctx, project, generation))
            {
                self.picker_decision(decision);
            }
            return true;
        }
        if escape
            && (self.drawer.cancel_drag()
                || self.mixer_panel.cancel_drag()
                || self.roll.cancel_drag()
                || self.mixer.cancel_drag())
        {
            return true;
        }
        if keys::settings_pressed(ctx) {
            ctx.memory_mut(egui::Memory::stop_text_input);
            self.settings = settings::Settings::default();
            self.info_panel = Some(InfoPanel::Settings);
            return true;
        }
        false
    }

    fn check_pending_pill_reset(&mut self, ctx: &Context) -> bool {
        enum ResetAction {
            Keep,
            Cancel,
            Reset,
        }
        let Some(reset) = self.pending_pill_reset.as_mut() else {
            return false;
        };
        let now = ctx.time();
        let (max_delay, max_dist) = ctx.options(|options| {
            (
                options.input_options.max_double_click_delay,
                options.input_options.max_click_dist,
            )
        });
        if now - reset.time >= max_delay {
            self.pending_pill_reset = None;
            return false;
        }
        let action = ctx.input(|input| {
            let mut action = ResetAction::Keep;
            for event in &input.events {
                match event {
                    Event::Text(_) | Event::Key { pressed: true, .. } => {
                        return ResetAction::Cancel;
                    }
                    Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        ..
                    } => {
                        if *button != PointerButton::Primary {
                            return ResetAction::Cancel;
                        }
                        let inside =
                            reset.rect.contains(*pos) && pos.distance(reset.pos) < max_dist;
                        if !inside {
                            return ResetAction::Cancel;
                        }
                        if *pressed {
                            reset.second_down = true;
                        } else if reset.second_down {
                            action = ResetAction::Reset;
                        }
                    }
                    _ => {}
                }
            }
            action
        });
        match action {
            ResetAction::Keep => false,
            ResetAction::Cancel => {
                self.pending_pill_reset = None;
                false
            }
            ResetAction::Reset => {
                let reset = self.pending_pill_reset.take().expect("pending pill reset");
                self.prompt.active = false;
                self.sound_form = None;
                self.suppress_pill_click = true;
                ctx.memory_mut(egui::Memory::stop_text_input);
                if let Some(command) = reset.command {
                    self.execute_with_message(command.into(), None, reset.generation);
                }
                true
            }
        }
    }

    fn toggle_mixer(&mut self) {
        if self.mixer_panel.open {
            self.mixer_panel.close();
            self.mixer.cancel_drag();
            if self.focus == Focus::Mixer {
                self.focus = Focus::Arrangement;
            }
        } else {
            self.mixer_panel.open = true;
            self.mixer.reset_controls();
            self.focus = Focus::Mixer;
        }
    }

    fn next_pane(&mut self, project: &Project, armed: Option<&str>) {
        if self.detail_device_focused()
            && self.inspected_bus(project).is_none()
            && let Some(index) = self.selected_index(project, armed)
            && self
                .patch_panel
                .tab_to_pad_sound(project, &project.tracks()[index])
        {
            return;
        }
        self.focus = match self.focus {
            Focus::Arrangement if self.drawer.open => Focus::Detail,
            Focus::Arrangement | Focus::Detail if self.mixer_panel.open => Focus::Mixer,
            Focus::Arrangement | Focus::Detail | Focus::Mixer => Focus::Arrangement,
        };
        if self.detail_device_focused() && self.inspected_bus(project).is_none() {
            self.patch_panel.enter();
        }
    }

    fn cursor_keys(&mut self, ctx: &Context, armed: Option<&str>) {
        match self.focus {
            Focus::Arrangement => {
                while let Some(key) =
                    keys::timeline_pressed(ctx, self.timeline.in_automation_mode())
                {
                    let shortcut = match key {
                        keys::TimelineKey::Edit(shortcut) => shortcut,
                        keys::TimelineKey::Clipboard(key) => {
                            let (project, generation) = self.frame_snapshot(ctx);
                            let status = self.handle.status();
                            let selected = self.selected_index(&project, status.armed.as_deref());
                            let action = self.timeline.clipboard_key(
                                key,
                                &project,
                                selected,
                                status.transport.position,
                            );
                            self.apply_timeline(ctx, Ok(Some(action)), generation);
                            continue;
                        }
                        keys::TimelineKey::Run(name, args) => {
                            self.command(name, args);
                            continue;
                        }
                    };
                    if matches!(shortcut, keys::TimelineShortcut::StepAudioGain(_))
                        && (self.timeline.dragging()
                            || ctx.input(|input| input.pointer.primary_down()))
                    {
                        continue;
                    }
                    let (fresh, generation) = self.handle.snapshot_with_generation();
                    let status = self.handle.status();
                    let armed = status.armed;
                    let selected = self
                        .selected_index(&fresh, armed.as_deref())
                        .map(|index| fresh.tracks()[index].id())
                        .or_else(|| {
                            armed
                                .as_deref()
                                .filter(|_| matches!(shortcut, keys::TimelineShortcut::Enter))
                        });
                    let result =
                        self.timeline
                            .key(shortcut, &fresh, selected, status.transport.position);
                    self.apply_timeline(ctx, result, generation);
                    if self.prompt.active
                        || self.param_search.is_some()
                        || self.pending_pick.is_some()
                    {
                        break;
                    }
                    if self.focus == Focus::Detail && self.detail_mode == DetailMode::Clip {
                        let project = self.handle.snapshot();
                        let is_audio = self
                            .selected_index(&project, armed.as_deref())
                            .is_some_and(|i| project.tracks()[i].kind() == TrackKind::Audio);
                        if !is_audio {
                            self.roll_keys(ctx, armed.as_deref());
                        }
                        break;
                    }
                }
            }
            Focus::Detail if self.detail_mode == DetailMode::Clip => {
                let project = self.handle.snapshot();
                if self.inspected_bus(&project).is_none() {
                    let is_audio = self
                        .selected_index(&project, armed)
                        .is_some_and(|i| project.tracks()[i].kind() == TrackKind::Audio);
                    if is_audio {
                        self.audio_clip_view.zoom_keys(ctx);
                    } else {
                        self.roll_keys(ctx, armed);
                    }
                }
            }
            Focus::Detail => {}
            Focus::Mixer => {
                while let Some(key) = keys::mixer_pressed(ctx) {
                    let project = self.handle.snapshot();
                    let armed = self.handle.status().armed;
                    let selected = self.selected_strip(&project, armed.as_deref());
                    if let keys::MixerKey::Strip(delta) = key {
                        if let Some(id) = Mixer::adjacent(&project, selected, delta) {
                            self.select_strip(&project, id);
                        }
                    } else if let Some(command) = self.mixer.key(&project, selected, key) {
                        self.execute(command.into());
                    }
                }
            }
        }
    }

    fn roll_keys(&mut self, ctx: &Context, armed: Option<&str>) {
        while let Some(key) = piano_roll::pressed(ctx) {
            let (fresh, generation) = self.handle.snapshot_with_generation();
            if let Some(track) = fresh.tracks().iter().find(|t| Some(t.id()) == armed) {
                let target = self.roll_target(track, &fresh);
                let edit = self.roll.key(key, target, &fresh, generation);
                let expected = matches!(key, piano_roll::KeyAction::Paste).then_some(generation);
                self.apply_roll(Some(track.key()), edit, expected);
            }
        }
    }

    fn overlay_input(&mut self, ctx: &Context) {
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.prompt.active = false;
            self.sound_form = None;
            self.confirm_leave = None;
            self.confirm_ab_save = None;
            self.overlay = None;
            self.info_panel = None;
        } else if self.confirm_leave.is_some()
            && !self.prompt.active
            && self.keyboard_midi.octave().is_none()
        {
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::D)) {
                self.answer_leave(ctx, LeaveChoice::Discard);
            } else if keys::save_answer(ctx) {
                self.answer_leave(ctx, LeaveChoice::Save);
            }
        }
    }

    fn controller_input(&mut self, input: &mut RawInput) {
        while let Some(request) = self.controller.as_ref().and_then(|rx| rx.try_recv().ok()) {
            if self.pending_open.is_some() {
                continue;
            }
            match request {
                UiRequest::Browser { track } => {
                    self.open_patch_picker(&self.handle.snapshot(), track.as_deref());
                }
                UiRequest::PatchPanel { track } => {
                    if self.handle.snapshot().note_track(&track).is_ok()
                        && self.select_track(&track)
                    {
                        self.open_detail(DetailMode::Device);
                    }
                }
                UiRequest::Key(key) => inject_key(input, key),
                UiRequest::Quantize { track } => self.quantize_selected(track.as_deref()),
            }
        }
    }

    fn quantize_selected(&mut self, track: Option<&str>) {
        let (project, generation) = self.handle.snapshot_with_generation();
        let target = track
            .and_then(|id| {
                project
                    .tracks()
                    .iter()
                    .find(|track| track.id() == id && track.kind() == TrackKind::Notes)
            })
            .map(|track| self.roll_target(track, &project));
        let edit = self.roll.quantize(target);
        self.apply_roll(
            target.map(|target| target.track.key()),
            edit,
            Some(generation),
        );
    }

    fn open_patch_picker(&mut self, project: &Project, armed: Option<&str>) {
        if let Some(track) = armed
            .and_then(|id| project.track(id).ok())
            .filter(|track| track.kind() == TrackKind::Notes)
        {
            self.pick_instrument(track, project, patch_picker::Mode::Browse);
        } else {
            self.fail("Add a track first (A).".into());
        }
    }

    fn pick_instrument(&mut self, track: &Track, project: &Project, mode: patch_picker::Mode) {
        let plugins = if matches!(mode, patch_picker::Mode::Browse) {
            Rc::clone(self.plugins.instruments(&self.handle))
        } else {
            Rc::from([])
        };
        self.patch_picker = Some(PatchPicker::new(track, project, mode, plugins));
    }

    fn picker_decision(&mut self, decision: patch_picker::Decision) {
        match decision {
            patch_picker::Decision::Close => self.patch_picker = None,
            patch_picker::Decision::Unavailable(message) => {
                self.fail(message);
                self.patch_picker = None;
            }
            patch_picker::Decision::Choose(command) => {
                if self.execute(command.into()).is_some() {
                    self.patch_picker = None;
                }
            }
            patch_picker::Decision::LoadPreset(command) => {
                self.execute_with_message(command.into(), Some("Loaded preset.".into()), None);
            }
            patch_picker::Decision::Audition(command) => {
                self.execute(command.into());
            }
            patch_picker::Decision::Remove(command, generation) => {
                if self
                    .execute_with_message(
                        command.into(),
                        Some("Sound deleted.".into()),
                        Some(generation),
                    )
                    .is_some()
                    && let Some(picker) = &mut self.patch_picker
                {
                    picker.refresh_library();
                }
            }
            patch_picker::Decision::Refused(message) => self.fail(message),
        }
    }

    fn answer_factory_edit(&mut self, ctx: &Context) {
        if let Some(copy) = keys::patch_answer(ctx)
            && let Some(edit) = self.patch_panel.pending.take()
            && copy
            && let Some(edit) = edit.confirm(&self.handle.snapshot())
        {
            self.apply_patch_edit(edit);
        }
    }

    fn patch_keys(&mut self, ctx: &Context) -> bool {
        loop {
            let (project, generation) = self.handle.snapshot_with_generation();
            let armed = self.handle.status().armed;
            let Some(track) = self
                .selected_index(&project, armed.as_deref())
                .map(|index| &project.tracks()[index])
                .filter(|track| track.kind() == TrackKind::Notes)
            else {
                return false;
            };
            let (handled, edit) = self.patch_panel.input(ctx, &project, track, generation);
            if !handled {
                return false;
            }
            if let Some(edit) = edit {
                self.apply_patch_edit(edit);
            }
            if self.prompt.active
                || self.confirm_library_save.is_some()
                || self.patch_picker.is_some()
                || self.patch_panel.pending.is_some()
            {
                return true;
            }
        }
    }

    fn apply_patch_edit(&mut self, edit: patch_panel::Edit) -> bool {
        match edit {
            patch_panel::Edit::Set(command) => self.execute(command.into()).is_some(),
            patch_panel::Edit::Insert(command, generation) => {
                let adds_plugin = matches!(
                    command,
                    Command::InsertAdd {
                        kind: ff_core::InsertKind::Clap,
                        ..
                    }
                );
                let reply = self.execute_with_message(command.into(), None, Some(generation));
                if adds_plugin
                    && let Some(id) = reply.as_ref().and_then(|value| value["insert"].as_str())
                {
                    self.effects_panel.select(id);
                }
                reply.is_some()
            }
            patch_panel::Edit::ReturnEffect(command, generation) => {
                let native = match &command {
                    Command::ReturnEffectAdd {
                        ret, plugin: None, ..
                    } => Some(ret.clone()),
                    Command::MasterEffectAdd { plugin: None, .. } => Some("master".into()),
                    _ => None,
                };
                let reply = self.execute_with_message(command.into(), None, Some(generation));
                if let Some(reply) = &reply {
                    if let Some(id) = reply["effect"].as_str() {
                        self.return_effects.select(id);
                    } else if let Some(ret) = native {
                        // Native adds append to the chain but do not return the block ID.
                        let (project, current) = self.handle.snapshot_with_generation();
                        if current == generation
                            && let Some(bus) = Bus::find(&project, &ret)
                            && let Some(effect) = bus.effects().last()
                        {
                            self.return_effects.select(effect.id());
                        }
                    }
                }
                reply.is_some()
            }
            patch_panel::Edit::OpenPlugin { target, generation } => {
                let message = format!("Opened editor for {target}.");
                self.execute_with_message(
                    Command::PluginShow { target }.into(),
                    Some(message),
                    Some(generation),
                )
                .is_some()
            }
            patch_panel::Edit::Parameters(request, generation) => self
                .execute_with_message(request, None, Some(generation))
                .is_some(),
            patch_panel::Edit::Prompt {
                prefix,
                value,
                generation,
                reset,
            } => {
                if self.suppress_pill_click {
                    return false;
                }
                self.error = false;
                self.pending_pill_reset = reset;
                self.prompt.open(&prefix, value.as_deref(), generation);
                true
            }
            patch_panel::Edit::Form(form, value) => {
                self.error = false;
                self.prompt.open("", value.as_deref(), None);
                self.sound_form = Some(form);
                true
            }
            patch_panel::Edit::SaveToLibrary(save, alias) => {
                self.save_to_library(save, alias, false)
            }
            patch_panel::Edit::Pick(track, mode) => {
                let project = self.handle.snapshot();
                if let Ok(track) = project.track(&track) {
                    self.pick_instrument(track, &project, mode);
                    true
                } else {
                    self.fail(format!("Track {track} is gone. Select another track."));
                    false
                }
            }
            patch_panel::Edit::Batch(request, message) => self
                .execute_with_message(request, message.map(str::to_owned), None)
                .is_some(),
            patch_panel::Edit::Error(message) => {
                self.fail(message);
                false
            }
        }
    }

    fn answer_library_save(&mut self, replace: bool) {
        if let Some(save) = self.confirm_library_save.take() {
            if replace {
                self.save_to_library(save, None, true);
            } else {
                self.apply_patch_edit(patch_panel::Edit::Form(
                    patch_panel::Form::LibraryName(save),
                    None,
                ));
            }
        }
    }

    fn save_to_library(
        &mut self,
        save: patch_panel::LibrarySave,
        alias: Option<String>,
        replace: bool,
    ) -> bool {
        let name = alias.as_deref().unwrap_or(&save.name);
        let message = format!("Saved {name} to the library.");
        let original_name = alias.is_none();
        let request = save.command(alias, replace).into();
        let reply = self.handle.execute_in_generation(request, save.generation);
        match reply.result {
            Ok(_) => {
                self.message = message;
                self.error = false;
                true
            }
            Err(error) if error.code == "library_exists" && original_name && !replace => {
                self.confirm_library_save = Some(save);
                true
            }
            Err(error) if error.code == "library_file_exists" && original_name => self
                .apply_patch_edit(patch_panel::Edit::Form(
                    patch_panel::Form::LibraryName(save),
                    None,
                )),
            Err(error) => {
                self.fail(error.message);
                false
            }
        }
    }

    fn open_prompt(&mut self, prefix: &str) {
        self.error = false;
        self.prompt.open(prefix, None, None);
    }

    fn command(&mut self, name: &str, args: &[&str]) {
        match Command::parse_text(name, args) {
            Ok(command) => {
                self.execute(command.into());
            }
            Err(error) => self.fail(error.to_string()),
        }
    }

    fn file_action(&mut self, ctx: &Context, action: FileAction) {
        match action {
            FileAction::Open => self.request_leave(ctx, Departure::Open(None)),
            FileAction::Save => {
                let (_, generation) = self.handle.snapshot_with_generation();
                self.save(ctx, None, None, generation);
            }
        }
    }

    fn request_leave(&mut self, ctx: &Context, departure: Departure) {
        let (_, generation) = self.handle.snapshot_with_generation();
        self.leave(ctx, departure, generation, LeaveChoice::Check);
    }

    fn answer_leave(&mut self, ctx: &Context, choice: LeaveChoice) {
        if let Some((departure, generation)) = self.confirm_leave.take() {
            self.leave(ctx, departure, generation, choice);
        }
    }

    fn leave(&mut self, ctx: &Context, departure: Departure, generation: u64, choice: LeaveChoice) {
        if self.pending_open.is_some() {
            return;
        }
        if self.handle.snapshot_with_generation().1 != generation {
            self.fail("The project changed. Try again.".into());
            return;
        }
        if choice == LeaveChoice::Check && self.handle.status().dirty {
            self.confirm_leave = Some((departure, generation));
            return;
        }
        // Even after choosing Save, wait for an open path before changing the project.
        if matches!(departure, Departure::Open(None)) {
            self.start_pick(
                ctx,
                FilePickerRequest::Open,
                PickFor::Open(choice),
                generation,
            );
            return;
        }
        if choice == LeaveChoice::Save {
            self.save(ctx, None, Some(departure), generation);
            return;
        }
        let discard = choice == LeaveChoice::Discard;
        match &departure {
            Departure::Quit => {
                if self
                    .execute_with_message(
                        Command::Quit { force: discard }.into(),
                        None,
                        Some(generation),
                    )
                    .is_none()
                    && !discard
                    && self.handle.status().dirty
                    && self.handle.snapshot_with_generation().1 == generation
                {
                    self.confirm_leave = Some((departure, generation));
                }
            }
            Departure::Open(file) => {
                let command = Command::Open {
                    file: file.clone(),
                    discard,
                    buffer: None,
                    no_audio: false,
                    no_midi: false,
                };
                self.start_open(ctx, command, generation, (!discard).then_some(departure));
            }
        }
    }

    fn start_open(
        &mut self,
        ctx: &Context,
        command: Command,
        generation: u64,
        confirm: Option<Departure>,
    ) {
        if self.pending_open.is_some() {
            return;
        }
        let Command::Open { file, .. } = &command else {
            unreachable!("only Open uses the open worker");
        };
        let (project, _, status) = self.handle.snapshot_with_status();
        if let Some(motion) = &mut self.motion {
            motion.observe(project, &status);
        }
        let path = file
            .as_deref()
            .map(Path::new)
            .or(status.project_path.as_deref());
        let name = path
            .and_then(Path::file_name)
            .and_then(|name| name.to_str());
        let label = format!("Opening {}…", name.unwrap_or(&status.name));
        let handle = self.handle.clone();
        let repaint = ctx.clone();
        let (send, result) = mpsc::channel();
        match thread::Builder::new()
            .name("open song".into())
            .spawn(move || {
                let reply = handle.execute_in_generation(command.into(), generation);
                if send.send(reply).is_ok() {
                    repaint.request_repaint();
                }
            }) {
            Ok(_) => {
                self.pending_open = Some(PendingOpen {
                    generation,
                    label,
                    confirm,
                    resume_prompt: std::mem::take(&mut self.prompt.active),
                    result,
                });
                ctx.memory_mut(egui::Memory::stop_text_input);
                ctx.request_repaint();
            }
            Err(error) => self.fail(format!("Could not start opening the song: {error}")),
        }
    }

    fn finish_open(&mut self) {
        let Some(pending) = &self.pending_open else {
            return;
        };
        let result = pending.result.try_recv();
        if matches!(result, Err(mpsc::TryRecvError::Empty)) {
            return;
        }
        let pending = self.pending_open.take().expect("pending open");
        let (project, generation, status) = self.handle.snapshot_with_status();
        // A successful open advances the generation once. An error leaves it unchanged.
        let opened = result.as_ref().is_ok_and(|reply| reply.result.is_ok());
        if generation != pending.generation + u64::from(opened) {
            return;
        }
        let Ok(reply) = result else {
            self.prompt.active = pending.resume_prompt;
            self.fail("The open worker closed without a result.".into());
            return;
        };
        if opened && let Some(motion) = &mut self.motion {
            motion.accept_local(project, &status, true);
        }
        if self
            .apply_reply(reply, "open", None, Some(pending.generation), false)
            .is_none()
        {
            self.prompt.active = pending.resume_prompt;
            // Finishing a take can make a previously clean project dirty.
            if status.dirty
                && let Some(departure) = pending.confirm
            {
                self.confirm_leave = Some((departure, generation));
            }
        }
    }

    fn ab_save_prompt(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Resolve A/B:");
            if ui.button("Keep & Save").clicked() {
                self.answer_ab_save(ui.ctx(), Command::AbKeep);
            } else if ui.button("Discard & Save").clicked() {
                self.answer_ab_save(ui.ctx(), Command::AbDiscard);
            } else if ui.button("Cancel").on_hover_text("Esc").clicked() {
                self.confirm_ab_save = None;
            }
        });
    }

    fn answer_ab_save(&mut self, ctx: &Context, command: Command) {
        if let Some(PendingSave {
            file,
            after,
            generation,
        }) = self.confirm_ab_save.take()
            && self
                .execute_with_message(command.into(), None, Some(generation))
                .is_some()
        {
            self.save(ctx, file, after, generation);
        }
    }

    fn save(
        &mut self,
        ctx: &Context,
        file: Option<String>,
        after: Option<Departure>,
        generation: u64,
    ) {
        let status = self.handle.status();
        if status.ab.is_some() {
            self.confirm_ab_save = Some(PendingSave {
                file,
                after,
                generation,
            });
        } else if file.is_some() || status.project_path.is_some() {
            self.save_to(ctx, file, after, generation);
        } else {
            let name = status.name.replace(['/', '\\'], "_");
            let request = FilePickerRequest::Save {
                filename: format!("{name}.ffp"),
            };
            self.start_pick(ctx, request, PickFor::Save(after), generation);
        }
    }

    fn save_to(
        &mut self,
        ctx: &Context,
        file: Option<String>,
        after: Option<Departure>,
        generation: u64,
    ) {
        if self
            .execute_with_message(Command::Save { file }.into(), None, Some(generation))
            .is_some()
            && let Some(departure) = after
        {
            self.leave(ctx, departure, generation, LeaveChoice::Check);
        }
    }

    fn start_pick(
        &mut self,
        ctx: &Context,
        request: FilePickerRequest,
        action: PickFor,
        generation: u64,
    ) {
        let (send, result) = mpsc::channel();
        let repaint = ctx.clone();
        let complete = Box::new(move |path| {
            if send.send(path).is_ok() {
                repaint.request_repaint();
            }
        });
        match self.file_picker.pick(request, complete) {
            Ok(()) => {
                self.pending_pick = Some(PendingPick {
                    generation,
                    action,
                    result,
                });
            }
            Err(error) => self.fail(format!("Could not start file picker: {error}")),
        }
    }

    fn finish_pick(&mut self, ctx: &Context) {
        let Some(pick) = &self.pending_pick else {
            return;
        };
        let result = pick.result.try_recv();
        if matches!(result, Err(mpsc::TryRecvError::Empty)) {
            return;
        }
        let PendingPick {
            generation, action, ..
        } = self.pending_pick.take().expect("pending picker");
        let file = match result {
            Ok(Ok(Some(path))) => match path.into_os_string().into_string() {
                Ok(file) => file,
                Err(_) => return self.fail("The file path is not valid UTF-8.".into()),
            },
            Ok(Ok(None)) => return,
            Ok(Err(error)) => return self.fail(format!("Could not pick a file: {error}")),
            Err(_) => return self.fail("The file picker closed without a result.".into()),
        };
        match action {
            PickFor::Open(choice) => {
                self.leave(ctx, Departure::Open(Some(file)), generation, choice);
            }
            PickFor::Save(after) => self.save(ctx, Some(file), after, generation),
            PickFor::ImportAudio { track, start } => {
                let (project, current) = self.handle.snapshot_with_generation();
                if current != generation {
                    return self.fail("The project changed before audio could be imported.".into());
                }
                let track = if let Some(key) = track {
                    let Some(track) = project.track_by_key(key) else {
                        return self.fail("The track for this audio import is gone.".into());
                    };
                    Some(track.id().to_owned())
                } else {
                    None
                };
                let command = Command::AudioImport {
                    file,
                    track,
                    start: Some(start),
                    length: None,
                    seconds: None,
                    source_stem: None,
                };
                self.execute_with_message(command.into(), None, Some(generation));
            }
        }
    }

    fn fail(&mut self, message: String) {
        self.message = message;
        self.error = true;
    }

    fn frame_snapshot(&mut self, ctx: &Context) -> (Arc<Project>, u64) {
        let (project, generation) = self.handle.snapshot_with_generation();
        if let Some((previous, old_generation)) = &self.selection_snapshot
            && *old_generation != generation
        {
            // Only an open rebinds a selection by its public ID. In-session edits
            // must never hand it to a different track that reused the number.
            let rebind = |key| {
                project
                    .track_by_key(key)
                    .or_else(|| project.track(previous.track_by_key(key)?.id()).ok())
                    .map(Track::key)
            };
            if let Some(StripSelection::Track(key)) = self.strip_override {
                self.strip_override = rebind(key).map(StripSelection::Track);
            }
            self.last_selected = self.last_selected.and_then(rebind);
            self.timeline.clear_clipboard();
            self.peak_marks = LiveMeters::default();
        } else if let Some((previous, _)) = &self.selection_snapshot
            && !Arc::ptr_eq(previous, &project)
            && previous
                .tracks()
                .iter()
                .zip(project.tracks())
                .any(|(old, new)| old.key() != new.key() || old.id() != new.id())
        {
            self.peak_marks.rekey_tracks(previous, &project);
            self.cancel_positional_edits(ctx);
        }
        self.selection_snapshot = Some((Arc::clone(&project), generation));
        (project, generation)
    }

    fn cancel_positional_edits(&mut self, ctx: &Context) {
        // These unfinished edits hold public IDs. Do not hand them to the tracks
        // that inherited those IDs. The selection and header drag use stable keys.
        self.timeline.cancel_drag();
        self.header_pills.cancel_drag();
        self.mixer.cancel_drag();
        self.patch_panel.cancel_drag();
        self.audio_clip_view.cancel_drag();
        self.pending_pill_reset = None;
        self.patch_panel.pending = None;
        self.timeline.params = param_catalog::ParamCatalog::default();
        let search = self.param_search.take().is_some();
        let sound_form = self.sound_form.take().is_some();
        let prompt = self.prompt.active && (self.prompt.generation.is_some() || sound_form);
        if prompt {
            self.prompt.active = false;
        }
        if search || prompt {
            ctx.memory_mut(egui::Memory::stop_text_input);
        }
    }

    fn selected_strip<'a>(&self, project: &'a Project, armed: Option<&'a str>) -> &'a str {
        self.strip_override
            .as_ref()
            .and_then(|selection| match selection {
                StripSelection::Bus(id) => Bus::find(project, id).map(Bus::id),
                StripSelection::Track(key) => project.track_by_key(*key).map(Track::id),
            })
            .or(armed)
            .unwrap_or("")
    }

    fn selected_index(&self, project: &Project, armed: Option<&str>) -> Option<usize> {
        let selected = self.selected_strip(project, armed);
        project
            .tracks()
            .iter()
            .position(|track| track.id() == selected)
    }

    fn select_strip(&mut self, project: &Project, id: &str) {
        if Bus::find(project, id).is_some() {
            self.strip_override = Some(StripSelection::Bus(id.to_owned()));
        } else {
            self.select_track(id);
        }
    }

    fn select_audio_track(&mut self, track: TrackKey) {
        self.strip_override = Some(StripSelection::Track(track));
    }

    fn select_added_audio(&mut self, id: Option<&str>) {
        if let Some(id) = id
            && let Ok(track) = self.handle.snapshot().track(id)
        {
            self.select_audio_track(track.key());
        }
    }

    fn select_track(&mut self, track: &str) -> bool {
        if let Ok(audio) = self.handle.snapshot().track(track)
            && audio.kind() == TrackKind::Audio
        {
            self.select_audio_track(audio.key());
            return true;
        }
        if self.handle.status().armed.as_deref() == Some(track)
            || self
                .execute(
                    Command::TrackArm {
                        track: track.to_owned(),
                    }
                    .into(),
                )
                .is_some()
        {
            self.strip_override = None;
            true
        } else {
            false
        }
    }

    fn toggle_selected_hum(&mut self) {
        let (project, generation) = self.handle.snapshot_with_generation();
        let status = self.handle.status();
        if let Some(index) = self.selected_index(&project, status.armed.as_deref()) {
            self.toggle_hum(&project.tracks()[index], &status, generation);
        }
    }

    fn toggle_hum(&mut self, track: &Track, status: &Status, generation: u64) {
        if track.kind() != TrackKind::Notes {
            return;
        }
        let id = track.id();
        if status.hum.mode == HumMode::Active && status.hum.track.as_deref() == Some(id) {
            self.execute_with_message(
                Command::HumDisable.into(),
                Some(format!("Hum to MIDI off on {id}.")),
                Some(generation),
            );
            return;
        }
        // Check the target before arming: changing arm ends a take or loses the old hum route.
        let blocker = if status.input.selected.is_none() {
            Some("Choose a microphone in Settings (Ctrl+,).")
        } else if status.recording {
            Some("Stop recording before enabling Hum to MIDI.")
        } else if status.input.state != InputState::Active {
            Some("Choose a working microphone in Settings (Ctrl+,).")
        } else if !status
            .input
            .tracks
            .iter()
            .any(|route| route.track == id && route.state == TrackInputState::Active)
        {
            Some("Assign an available input channel in Settings (Ctrl+,).")
        } else {
            None
        };
        if let Some(message) = blocker {
            self.fail(message.into());
            return;
        }
        if status.armed.as_deref() != Some(id)
            && self
                .execute_with_message(
                    Command::TrackArm { track: id.into() }.into(),
                    None,
                    Some(generation),
                )
                .is_none()
        {
            return;
        }
        if self
            .execute_with_message(
                Command::HumEnable.into(),
                Some(format!("Hum to MIDI listening on {id}.")),
                Some(generation),
            )
            .is_some()
        {
            self.strip_override = None;
        }
    }

    fn apply_timeline(
        &mut self,
        ctx: &Context,
        result: Result<Option<timeline::TimelineAction>, ff_core::ValueError>,
        generation: u64,
    ) {
        use timeline::{AfterCommand, PointAction, TimelineAction};
        match result {
            Ok(Some(TimelineAction::Run(request, after))) => {
                let expected = matches!(
                    after,
                    AfterCommand::Cut(_)
                        | AfterCommand::Paste(_)
                        | AfterCommand::KeepRange
                        | AfterCommand::TimeRange(_)
                        | AfterCommand::SelectClips { .. }
                )
                .then_some(generation);
                if self.execute_with_message(request, None, expected).is_some() {
                    self.apply_after_timeline(after);
                }
            }
            Ok(Some(TimelineAction::SeekIfStopped(command))) => self.seek_if_stopped(command),
            Ok(Some(TimelineAction::Copy(clips))) => {
                self.message = self.timeline.store_clips(clips, "Copied");
                self.error = false;
            }
            Ok(Some(TimelineAction::Prompt(prefix, value))) => {
                self.error = false;
                self.prompt
                    .open(&prefix, value.as_deref(), Some(generation));
            }
            Ok(Some(TimelineAction::SearchParams(track))) => {
                let (project, generation) = self.handle.snapshot_with_generation();
                self.timeline.params.sync(&project, generation);
                if let Ok(track) = project.track(&track) {
                    let effects = self.plugins.effects(&self.handle);
                    match self
                        .timeline
                        .params
                        .open(&self.handle, &project, track, effects)
                    {
                        Ok(search) => self.param_search = Some(search),
                        Err(error) => self.fail(error.to_string()),
                    }
                }
            }
            Ok(Some(TimelineAction::ImportAudio { track, start })) => self.start_pick(
                ctx,
                FilePickerRequest::ImportAudio,
                PickFor::ImportAudio { track, start },
                generation,
            ),
            Ok(Some(TimelineAction::Refused(message))) => self.fail(message),
            Ok(Some(TimelineAction::FocusClip)) => self.open_clip_view(),
            Ok(Some(TimelineAction::FocusArrangement)) => self.focus = Focus::Arrangement,
            Ok(Some(TimelineAction::Point { track, next })) => {
                self.focus = Focus::Arrangement;
                if !self.select_track(&track) {
                    return;
                }
                match next {
                    PointAction::Stay => {}
                    PointAction::Add(start) => {
                        self.execute(
                            Command::ClipAdd {
                                track,
                                start,
                                length: Ticks::BAR,
                            }
                            .into(),
                        );
                    }
                    PointAction::Seek(command) => self.seek_if_stopped(command),
                    PointAction::EditAutomation(Ok(command)) => {
                        self.execute(command.into());
                    }
                    PointAction::EditAutomation(Err(message)) => self.fail(message.into()),
                    PointAction::FocusClip => self.open_clip_view(),
                }
            }
            Ok(None) => {}
            Err(error) => self.fail(error.to_string()),
        }
    }

    fn apply_after_timeline(&mut self, after: timeline::AfterCommand) {
        use timeline::AfterCommand;
        match after {
            AfterCommand::Stay | AfterCommand::KeepRange => {}
            AfterCommand::ClearClipSelection => self.timeline.clear_clip_selection(),
            AfterCommand::TimeRange(Some(range)) => self.timeline.select_time_range(range),
            AfterCommand::TimeRange(None) => {
                self.timeline.clear_time_range();
            }
            AfterCommand::SelectClips { ids, anchor, track } => {
                self.timeline.select_clips(ids, anchor);
                self.select_track(&track);
                self.focus = Focus::Arrangement;
            }
            AfterCommand::Cut(clips) => {
                self.message = self.timeline.finish_cut(clips);
            }
            AfterCommand::Paste(message) => {
                self.timeline.clear_time_range();
                self.message = message;
            }
            AfterCommand::FocusClip => self.open_clip_view(),
            AfterCommand::FollowBar { bar, anchor } => {
                self.timeline.follow_bar(bar, anchor);
            }
            AfterCommand::FollowBreakpoint(beat) => {
                self.timeline.follow_automation_cursor(beat);
            }
            AfterCommand::SelectTrack(track) => {
                self.select_track(&track);
            }
            AfterCommand::FollowClip { anchor, track } => {
                self.timeline.follow_clip(anchor);
                self.select_track(&track);
                self.focus = Focus::Arrangement;
            }
        }
    }

    fn seek_if_stopped(&mut self, command: Command) {
        if !self.handle.status().transport.playing {
            self.execute(command.into());
        }
    }

    fn open_clip_view(&mut self) {
        if matches!(self.strip_override, Some(StripSelection::Bus(_))) {
            self.strip_override = None;
        }
        self.open_detail(DetailMode::Clip);
        self.focus = Focus::Detail;
    }

    fn roll_target<'a>(
        &self,
        track: &'a Arc<Track>,
        project: &'a Project,
    ) -> piano_roll::Target<'a> {
        piano_roll::Target {
            track,
            clip: self.timeline.roll_clip(track),
            kit: track
                .patch()
                .and_then(|reference| project.resolve_kit(reference).ok())
                .map(|(kit, _)| kit),
            scale: project.scale().copied(),
            bar: self.timeline.cursor_beat(),
        }
    }

    fn apply_roll(
        &mut self,
        track: Option<TrackKey>,
        edit: piano_roll::EditResult,
        generation: Option<u64>,
    ) {
        match edit {
            Ok(Some(piano_roll::Edit::Request {
                request,
                length,
                message,
            })) => {
                if let Some(reply) = self.execute_with_message(request, message, generation)
                    && let Some(track) = track
                {
                    self.roll.committed(track, length, &reply);
                }
            }
            Ok(Some(piano_roll::Edit::Message(message))) => {
                self.message = message;
                self.error = false;
            }
            Ok(None) => {}
            Err(error) => self.fail(error.to_string()),
        }
    }

    fn execute(&mut self, request: Request) -> Option<Value> {
        self.execute_with_message(request, None, None)
    }

    fn execute_with_message(
        &mut self,
        request: Request,
        message: Option<String>,
        generation: Option<u64>,
    ) -> Option<Value> {
        if self.pending_open.is_some() {
            return None;
        }
        let name = match &request {
            Request::Command(command) => command.spec().name,
            Request::Batch(_) => "batch",
        };
        let adds_audio = matches!(
            &request,
            Request::Command(Command::TrackAdd { audio: true, .. } | Command::AudioImport { .. })
        );
        if let Some(motion) = &mut self.motion {
            let project = self.handle.snapshot();
            if !motion.is_current(&project) {
                let status = self.handle.status();
                if Arc::ptr_eq(&project, &self.handle.snapshot()) {
                    motion.observe(project, &status);
                }
            }
        }
        let reply = if let Some(generation) = generation {
            self.handle.execute_in_generation(request, generation)
        } else {
            self.handle.execute(request)
        };
        if reply.result.is_ok()
            && let Some(motion) = &mut self.motion
            && !motion.is_revision(reply.revision)
        {
            let status = self.handle.status();
            motion.accept_local(self.handle.snapshot(), &status, false);
        }
        self.apply_reply(reply, name, message, generation, adds_audio)
    }

    fn apply_reply(
        &mut self,
        reply: Reply,
        name: &str,
        message: Option<String>,
        generation: Option<u64>,
        adds_audio: bool,
    ) -> Option<Value> {
        match reply.result {
            Ok(value) => {
                self.error = false;
                if adds_audio {
                    self.select_added_audio(value["track"].as_str());
                }
                if let Some(message) = message.or_else(|| playback_warnings(name, &value)) {
                    self.message = message;
                } else if name == "audio import"
                    && let (Some(track), Some(clip), Some(file), Some(seconds)) = (
                        value["track"].as_str(),
                        value["clip"].as_str(),
                        value["file"].as_str(),
                        value["seconds"].as_f64(),
                    )
                {
                    self.message =
                        format!("Added clip {clip} ({file}, {seconds:.2} s) to {track}.");
                } else if matches!(name, "audio scale" | "scale detect" | "scale report") {
                    self.show_key_output(name, &value);
                } else if matches!(name, "audio fundamental" | "tune detect" | "tune set") {
                    self.show_command_text(ff_engine::query::pitch_summary(name, &value));
                } else if name == "scale fix" {
                    self.show_command_output(&value);
                } else if name == "scale match" {
                    self.message = ff_engine::query::scale_match_summary(&value);
                } else if let Some(track) = value.get("track").and_then(Value::as_str) {
                    self.message = format!("Added track {track}.");
                } else if let Some(ret) = value.get("return").and_then(Value::as_str) {
                    self.message = format!("Added return {ret}.");
                } else if let Some(note) = value.get("note").and_then(Value::as_str) {
                    self.message = format!("Added note {note}.");
                } else if let Some(clip) = value.get("clip").and_then(Value::as_str) {
                    self.message = format!("Added clip {clip}.");
                } else if name == "tempo set"
                    && let Some(tempo) = value.get("tempo").and_then(Value::as_f64)
                {
                    self.message = format!("Tempo set to {tempo} BPM.");
                } else if let Some(message) = command_result_message(name, &value) {
                    self.message = message;
                } else if name == "save"
                    && let Some(copied @ 1..) = value["copied"].as_u64()
                {
                    let suffix = if copied == 1 { "" } else { "s" };
                    self.message = format!("Saved project (copied {copied} audio file{suffix}).");
                } else if let Some(command) = value.get("command").and_then(Value::as_str) {
                    self.message = format!("Applied {command}.");
                } else if let Some(project) = value.get("project").and_then(Value::as_str) {
                    self.message = format!("Created {project}.");
                } else if let Some(file) = value.get("file").and_then(Value::as_str) {
                    self.message = format!("Applied {name}: {file}");
                } else if let Some(applied) = value.get("applied").and_then(Value::as_u64) {
                    self.message = format!("Applied {applied} edits.");
                } else if value.is_object() || value.is_array() {
                    self.show_command_output(&value);
                } else {
                    self.message = value.to_string();
                }
                Some(value)
            }
            Err(error) => {
                if generation.is_some() && name == "note copy" && error.code == "project_changed" {
                    self.message = "Nothing to paste.".into();
                    self.error = false;
                } else if name == "plugin show" {
                    self.fail(format!("{} {}", error.message, error.hint));
                } else {
                    self.fail(error.message);
                }
                None
            }
        }
    }

    fn show_key_output(&mut self, command: &str, value: &Value) {
        if command == "audio scale" {
            // Keep the key and tuning in view; raw chroma is available in CLI JSON.
            self.show_command_output(&serde_json::json!({
                "file": value["file"], "name": value["name"],
                "confidence": value["confidence"], "tuning_cents": value["tuning_cents"],
                "alternatives": value["alternatives"],
            }));
        } else {
            let summary = ff_engine::query::scale_summary(value);
            self.show_command_text(summary.trim_end().into());
        }
    }

    fn show_command_output(&mut self, value: &Value) {
        if let Ok(text) = serde_json::to_string_pretty(value) {
            self.show_command_text(text);
        }
    }

    fn show_command_text(&mut self, text: String) {
        self.overlay = Some(text);
        self.message = "Command complete".into();
    }
}

fn playback_warnings(name: &str, value: &Value) -> Option<String> {
    if !matches!(name, "play" | "record") {
        return None;
    }
    let warnings = value["warnings"].as_array()?;
    let message = warnings
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    (!message.is_empty()).then_some(message)
}

fn command_result_message(name: &str, value: &Value) -> Option<String> {
    match name {
        "ab start" | "ab switch" => {
            let side = value["side"].as_str()?.to_ascii_uppercase();
            Some(format!("Auditioning {side}."))
        }
        "ab match" => Some(if value["loudness_match"].as_bool()? {
            "A/B loudness matching on.".into()
        } else {
            "A/B loudness matching off.".into()
        }),
        "ab keep" => Some("Kept B.".into()),
        "ab discard" => Some("Discarded B.".into()),
        "clip split" => {
            let left = value["left"].as_str()?;
            let right = value["right"].as_str()?;
            Some(format!("Split clip {left} into {left} and {right}."))
        }
        "kit audition" | "patch audition" if value.get("pad").is_some() => {
            let kit = value["kit"].as_str().or_else(|| value["patch"].as_str())?;
            Some(if let Some(note) = value["pad"].as_u64() {
                format!("Playing {kit}, pad {note}.")
            } else {
                format!("Playing {kit}.")
            })
        }
        "patch audition" => {
            let pitch = u8::try_from(value["pitch"].as_u64()?).ok()?;
            let patch = value["patch"].as_str()?;
            Some(format!(
                "Playing {patch} at {}.",
                piano_roll::pitch_name(pitch)
            ))
        }
        _ => None,
    }
}

fn inject_key(input: &mut RawInput, key: UiKey) {
    let key = match key {
        UiKey::Up => Key::ArrowUp,
        UiKey::Down => Key::ArrowDown,
        UiKey::Left => Key::ArrowLeft,
        UiKey::Right => Key::ArrowRight,
        UiKey::Enter => Key::Enter,
    };
    // Every hardware push is a tap, not a held or repeating key.
    for pressed in [true, false] {
        input.events.push(Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
    }
}

struct DetailOutcome {
    switch_mode: Option<DetailMode>,
    focus_detail: bool,
    patch_edit: Option<patch_panel::Edit>,
    effect_edit: Option<patch_panel::Edit>,
    roll_edit: piano_roll::EditResult,
}

impl Default for DetailOutcome {
    fn default() -> Self {
        Self {
            switch_mode: None,
            focus_detail: false,
            patch_edit: None,
            effect_edit: None,
            roll_edit: Ok(None),
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "clip detail dispatches bus message, audio clip view, and piano roll + summary"
)]
fn draw_clip_detail(
    ui: &mut Ui,
    body_rect: Rect,
    tempo: f64,
    status: &Status,
    generation: u64,
    char_width: f32,
    enabled: bool,
    focused: bool,
    bus: Option<Bus<'_>>,
    track: Option<&Track>,
    roll_target: Option<piano_roll::Target<'_>>,
    cursor_beat: f64,
    palette: &Palette,
    frame: &patch_panel::Frame<'_>,
    audio_clip_view: &mut AudioClipView,
    roll: &mut Roll,
    outcome: &mut DetailOutcome,
) {
    if let Some(bus) = bus {
        if !enabled {
            ui.disable();
        }
        outcome.switch_mode = detail_tabs(ui, DetailMode::Clip, Some(bus.id()), palette);
        ui.separator();
        ui.centered_and_justified(|ui| {
            ui.label(
                RichText::new("No clips on bus — press Shift+Tab for Device View")
                    .color(palette.muted),
            );
        });
    } else if let Some(audio_track) = track.filter(|track| track.kind() == TrackKind::Audio) {
        if !enabled {
            ui.disable();
        }
        let left_w = (char_width * 30.0)
            .clamp(190.0, 270.0)
            .min(body_rect.width() * 0.45);
        let (left_rect, right_rect) = body_rect.split_left_right_at_x(body_rect.left() + left_w);
        let mut left_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(left_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        outcome.switch_mode = detail_tabs(&mut left_ui, DetailMode::Clip, None, palette);
        left_ui.separator();
        outcome.patch_edit = audio_clip_view.draw_controls(&mut left_ui, tempo, palette, frame);
        outcome.focus_detail |= outcome.patch_edit.is_some();
        ui.painter().vline(
            left_rect.right(),
            body_rect.y_range(),
            Stroke::new(1.0, palette.selection),
        );
        let wave_rect = Rect::from_min_max(
            egui::pos2(right_rect.left() + 1.0, right_rect.top()),
            right_rect.max,
        );
        let mut right_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(wave_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        if audio_clip_view.draw_waveform_pane(&mut right_ui, tempo, audio_track, palette, frame) {
            outcome.focus_detail = true;
        }
    } else {
        let roll_rect = if body_rect.width() >= 420.0 {
            let left_w = (char_width * 22.0)
                .clamp(142.0, 184.0)
                .min(body_rect.width() * 0.28);
            let (left_rect, right_rect) =
                body_rect.split_left_right_at_x(body_rect.left() + left_w);
            let mut left_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(left_rect)
                    .layout(Layout::top_down(Align::Min)),
            );
            if !enabled {
                left_ui.disable();
            }
            outcome.switch_mode = detail_tabs(&mut left_ui, DetailMode::Clip, None, palette);
            left_ui.separator();
            outcome.patch_edit = audio_clip_view.draw_midi_summary(
                &mut left_ui,
                roll_target.and_then(|t| t.clip),
                cursor_beat,
                palette,
                generation,
            );
            outcome.focus_detail |= outcome.patch_edit.is_some();
            ui.painter().vline(
                left_rect.right(),
                body_rect.y_range(),
                Stroke::new(1.0, palette.selection),
            );
            Rect::from_min_max(
                egui::pos2(right_rect.left() + 1.0, right_rect.top()),
                right_rect.max,
            )
        } else {
            body_rect
        };
        let mut roll_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(roll_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        let mut roll_focused = focused;
        outcome.roll_edit = roll.show(
            &mut roll_ui,
            roll_target,
            status,
            palette,
            enabled,
            &mut roll_focused,
        );
        outcome.focus_detail |= roll_focused;
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "device detail dispatches track and bus cards with the current drawer state"
)]
fn draw_device_detail(
    ui: &mut Ui,
    project: &Project,
    enabled: bool,
    focused: bool,
    bus: Option<Bus<'_>>,
    track: Option<&Track>,
    palette: &Palette,
    frame: &patch_panel::Frame<'_>,
    patch_panel: &mut PatchPanel,
    effects_panel: &mut EffectsPanel,
    return_effects: &mut ReturnEffectsPanel,
    outcome: &mut DetailOutcome,
) {
    if !enabled {
        ui.disable();
    }
    let context_label = bus.map(Bus::id).or_else(|| track.map(Track::id));
    outcome.switch_mode = detail_tabs(ui, DetailMode::Device, context_label, palette);
    ui.separator();
    if let Some(bus) = bus {
        patch_panel.cancel_drag();
        effects_panel.hide(ui.ctx(), frame.handle);
        outcome.effect_edit = return_effects.draw(ui, bus, palette, frame);
    } else if let Some(track) = track {
        use patch_panel::device_chain::{Card, Chain};
        return_effects.hide(ui.ctx());
        Chain::show(
            ui,
            (frame.generation, track.id()),
            palette,
            frame.meters,
            |ui, chain| {
                if track.kind() == TrackKind::Notes {
                    let title = project.track_sound(track).map_or_else(
                        || {
                            if track.clap_id().is_some() {
                                "CLAP Instrument"
                            } else {
                                "Instrument"
                            }
                        },
                        |sound| match sound.payload {
                            ff_core::CatalogPayload::Kit(_) => "Drum Kit",
                            _ => "Instrument",
                        },
                    );
                    let (_, (), content) = chain.card(
                        ui,
                        Card {
                            id: "instrument",
                            title,
                            width: 344.0,
                            bypassed: false,
                            focus: false,
                        },
                        patch_panel,
                        |_, _, _| (),
                        |ui, panel| panel.draw(ui, project, track, palette, focused, frame),
                    );
                    if let Some((selected, edit)) = content {
                        outcome.focus_detail |= selected || edit.is_some();
                        outcome.patch_edit = edit;
                    } else {
                        patch_panel.cancel_drag();
                    }
                } else {
                    patch_panel.cancel_drag();
                }
                chain.meter(ui, None);
                outcome.effect_edit = effects_panel.draw(ui, chain, project, track, palette, frame);
            },
        );
    } else {
        patch_panel.cancel_drag();
        effects_panel.hide(ui.ctx(), frame.handle);
        return_effects.hide(ui.ctx());
        ui.label("No track selected");
    }
}

fn detail_tabs(
    ui: &mut Ui,
    active: DetailMode,
    context: Option<&str>,
    palette: &Palette,
) -> Option<DetailMode> {
    let mut clicked = None;
    Frame::NONE
        .inner_margin(egui::Margin::symmetric(4, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (mode, label) in [(DetailMode::Clip, "Clip"), (DetailMode::Device, "Device")] {
                    let selected = active == mode;
                    let text = if selected {
                        RichText::new(label).strong().color(palette.accent())
                    } else {
                        RichText::new(label).color(palette.dark_foreground)
                    };
                    let response = ui.selectable_label(selected, text);
                    if selected {
                        ui.painter().hline(
                            response.rect.x_range(),
                            response.rect.bottom(),
                            Stroke::new(2.0, palette.accent()),
                        );
                    }
                    if response.clicked() {
                        clicked = Some(mode);
                    }
                }
                if let Some(ctx_label) = context
                    && ui.available_width() > 60.0
                {
                    ui.label(
                        RichText::new(format!("· {ctx_label}")).color(palette.dark_foreground),
                    );
                }
                if ui.available_width() > 70.0 {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new("Shift+Tab").small().color(palette.muted));
                    });
                }
            });
        });
    clicked
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _ctx: &Context, input: &mut RawInput) {
        self.controller_input(input);
        // If a backend delivers both forms in a frame, prefer the text event.
        let mut pastes = input
            .events
            .iter()
            .filter(|event| matches!(event, Event::Paste(_)))
            .count();
        if pastes > 0 {
            input.events.retain(|event| {
                if pastes > 0 && keys::paste_key(event) {
                    pastes -= 1;
                    return false;
                }
                true
            });
        }
    }

    fn output_hook(&mut self, _ctx: &Context, output: &mut egui::FullOutput) {
        // Selectable labels emit CopyText after the widgets finish drawing.
        self.prompt.capture_copy(&output.platform_output.commands);
    }

    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.logic(ctx);
    }
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.draw(ui, SessionHandle::meters_into);
    }
}
