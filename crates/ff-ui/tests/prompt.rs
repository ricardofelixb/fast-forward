//! The command prompt shares the session and keeps unsuccessful input editable.
#![forbid(unsafe_code)]

use std::{
    collections::VecDeque,
    io::Write as _,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use egui::{Event, Key, Modifiers, Role, ViewportEvent, ViewportId};
use egui_kittest::{
    Harness,
    kittest::{By, NodeT, Queryable},
};
use ff_core::{Command, Ticks, registry};
use ff_engine::{Request, Session, audio::AudioOptions};
use ff_ui::{App, FilePicker, FilePickerCompletion, FilePickerRequest, UiOptions};

fn parse(line: &str) -> anyhow::Result<Request> {
    let words: Vec<_> = line.split_whitespace().collect();
    let spec = registry()
        .iter()
        .filter(|spec| words.starts_with(&spec.name.split_whitespace().collect::<Vec<_>>()))
        .max_by_key(|spec| spec.name.len())
        .ok_or_else(|| anyhow::anyhow!("not a command"))?;
    let count = spec.name.split_whitespace().count();
    Ok(Command::parse_text(spec.name, &words[count..])?.into())
}

fn type_key(harness: &mut Harness<'_>, key: Key, text: &str) {
    // A native keypress delivers both events in one frame. Harness::event queues
    // each event for a separate frame, so write to RawInput instead.
    harness.input_mut().events.extend([
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        },
        Event::Text(text.into()),
    ]);
}

fn silent_session() -> ff_engine::SessionHandle {
    Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .expect("start a silent session")
}

fn dirty_prompt() -> Harness<'static> {
    let handle = silent_session();
    handle
        .execute(
            Command::parse_text("track add", &[])
                .expect("track add command")
                .into(),
        )
        .result
        .expect("add the track to rename");
    window(handle)
}

type Pick = (FilePickerRequest, Option<PathBuf>);

#[derive(Clone, Debug)]
struct Picks(Arc<Mutex<VecDeque<Pick>>>);

impl Picks {
    fn new(answers: impl IntoIterator<Item = Pick>) -> Self {
        Self(Arc::new(Mutex::new(answers.into_iter().collect())))
    }

    fn is_empty(&self) -> bool {
        self.0.lock().expect("picker queue").is_empty()
    }

    fn answer(&self, request: &FilePickerRequest, complete: FilePickerCompletion) {
        let (expected, answer) = self
            .0
            .lock()
            .expect("picker queue")
            .pop_front()
            .expect("unexpected picker request");
        assert_eq!(*request, expected);
        complete(Ok(answer));
    }
}

impl FilePicker for Picks {
    fn pick(
        &self,
        request: FilePickerRequest,
        complete: FilePickerCompletion,
    ) -> std::io::Result<()> {
        self.answer(&request, complete);
        Ok(())
    }
}

fn window(handle: ff_engine::SessionHandle) -> Harness<'static> {
    window_with_picks(handle, Picks::new([]))
}

fn window_with_picks(handle: ff_engine::SessionHandle, picks: Picks) -> Harness<'static> {
    let mut app = None;
    Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .build_ui(move |ui| {
            app.get_or_insert_with(|| {
                App::new(
                    ui.ctx(),
                    handle.clone(),
                    UiOptions {
                        parse_line: parse,
                        controller: None,
                    },
                )
                .with_file_picker(picks.clone())
            })
            .show(ui);
        })
}

fn click(harness: &mut Harness<'_>, label: &str) {
    harness
        .get(By::new().label(label).predicate(|node| !node.is_disabled()))
        .click();
    harness.step();
    harness.step();
}

fn wait_for_open(ui: &mut Harness<'_>) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while ui.query_by_label("Applied open.").is_none() {
        assert!(
            Instant::now() < deadline,
            "the window did not apply the open reply"
        );
        thread::sleep(Duration::from_millis(10));
        ui.step();
    }
}

fn save_picker(handle: &ff_engine::SessionHandle) -> FilePickerRequest {
    FilePickerRequest::Save {
        filename: format!("{}.ffp", handle.status().name),
    }
}

#[test]
fn save_shortcut_saves_a_titled_song_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in place.ffp");
    let handle = silent_session();
    for line in ["track add Lead", "tempo set 90"] {
        handle.execute(parse(line).unwrap()).result.unwrap();
    }
    handle
        .execute(
            Command::Save {
                file: Some(path.to_str().unwrap().into()),
            }
            .into(),
        )
        .result
        .unwrap();
    handle
        .execute(parse("tempo set 123").unwrap())
        .result
        .unwrap();

    let mut ui = window(handle.clone());
    ui.key_press_modifiers(Modifiers::CTRL, Key::S);
    ui.step();

    assert!(!handle.status().dirty);
    assert_eq!(
        handle.status().project_path.as_deref(),
        Some(path.as_path())
    );
    assert_eq!(ff_core::Project::load(&path).unwrap(), *handle.snapshot());
}

#[test]
fn ab_controls_only_show_during_comparison_and_switch_live() {
    let handle = silent_session();
    let run = |line| handle.execute(parse(line).unwrap()).result.unwrap();
    let mut ui = window(handle.clone());
    ui.key_press_modifiers(Modifiers::ALT, Key::A);
    ui.step();
    assert!(ui.query_by_label("A/B").is_none());
    assert!(ui.query_by_label("Keep B").is_none());
    assert_eq!(handle.snapshot().tracks(), []);

    handle
        .execute(
            Command::AbStart {
                title: Some("  ".into()),
            }
            .into(),
        )
        .result
        .unwrap();
    run("play");
    ui.set_size(egui::vec2(300.0, 600.0)).step();
    ui.get_by_label("A/B");
    let title = "A long title to check the comparison strip at narrow widths";
    handle
        .execute(
            Command::AbStart {
                title: Some(format!("  {title}  ")),
            }
            .into(),
        )
        .result
        .unwrap();
    ui.step();
    assert!(ui.get_by_label(title).rect().width() < 100.0);
    let discard = ui.get_by_label("Discard B").rect();
    assert!(discard.right() < 300.0);
    click(&mut ui, "Auditioning B; switch to A");
    assert_eq!(handle.status().ab.unwrap().side, ff_core::AbSide::A);
    ui.key_press_modifiers(Modifiers::ALT, Key::A);
    ui.step();
    assert_eq!(handle.status().ab.unwrap().side, ff_core::AbSide::B);
    assert!(handle.status().transport.playing);
    click(&mut ui, "Match loudness");
    assert!(handle.status().ab.unwrap().loudness_match);
    click(&mut ui, "Match loudness");
    assert!(!handle.status().ab.unwrap().loudness_match);
    run("track add Lead");
    click(&mut ui, "Keep B");
    assert!(handle.status().ab.is_none());
    assert_eq!(handle.snapshot().tracks().len(), 1);
    run("ab start Remove");
    run("track remove t1");
    ui.step();
    click(&mut ui, "Discard B");
    assert!(handle.status().ab.is_none());
    assert_eq!(handle.snapshot().tracks().len(), 1);
}

#[test]
fn ab_save_prompt_cancel_keep_and_discard() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("comparison.ffp");
    let handle = silent_session();
    let run = |line| handle.execute(parse(line).unwrap()).result.unwrap();
    run("ab start Add");
    run("track add Lead");
    let picks = Picks::new([(save_picker(&handle), Some(path.clone()))]);
    let mut ui = window_with_picks(handle.clone(), picks.clone());
    ui.set_size(egui::vec2(300.0, 600.0)).step();
    ui.key_press_modifiers(Modifiers::CTRL, Key::S);
    ui.run_steps(2);
    ui.get_by_label("Keep & Save");
    ui.get_by_label("Discard & Save");
    let cancel = ui.get_by_label("Cancel").rect();
    assert!(cancel.right() < 300.0 && cancel.bottom() < 600.0);
    click(&mut ui, "Cancel");
    assert!(handle.status().ab.is_some());
    assert!(!path.exists());
    ui.key_press_modifiers(Modifiers::CTRL, Key::S);
    ui.step();
    click(&mut ui, "Keep & Save");
    ui.step();
    assert!(picks.is_empty());
    assert!(handle.status().ab.is_none());
    let kept = ff_core::Project::load(&path).unwrap();
    assert_eq!(kept.tracks().len(), 1);

    run("ab start Remove");
    run("track remove t1");
    ui.input_mut()
        .viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .events
        .push(ViewportEvent::Close);
    ui.step();
    click(&mut ui, "Save");
    ui.step();
    ui.get_by_label("Keep & Save");
    click(&mut ui, "Discard & Save");
    assert!(handle.is_quitting());
    assert!(handle.status().ab.is_none());
    assert_eq!(ff_core::Project::load(&path).unwrap(), kept);
}

#[test]
fn ab_save_before_open_can_cancel_then_resume_departure() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("save me.ffp");
    let target = dir.path().join("open me.ffp");
    ff_core::Project::new("Open me").save(&target).unwrap();
    let handle = silent_session();
    for line in ["ab start Review", "track add Lead"] {
        handle.execute(parse(line).unwrap()).result.unwrap();
    }
    let picks = Picks::new([
        (FilePickerRequest::Open, Some(target.clone())),
        (FilePickerRequest::Open, Some(target.clone())),
        (save_picker(&handle), Some(original.clone())),
    ]);
    let mut ui = window_with_picks(handle.clone(), picks.clone());
    for choice in ["Cancel", "Keep & Save"] {
        ui.key_press_modifiers(Modifiers::CTRL, Key::O);
        ui.step();
        click(&mut ui, "Save");
        click(&mut ui, choice);
        if choice == "Cancel" {
            assert!(handle.status().ab.is_some());
            assert!(handle.status().project_path.is_none());
            assert!(!original.exists());
        }
    }
    assert!(picks.is_empty());
    wait_for_open(&mut ui);
    assert_eq!(
        handle.status().project_path.as_deref(),
        Some(target.as_path())
    );
    assert!(handle.status().ab.is_none());
    assert_eq!(ff_core::Project::load(&original).unwrap().tracks().len(), 1);
}

#[test]
fn ab_typed_save_keeps_the_explicit_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("typed.ffp");
    let handle = silent_session();
    handle
        .execute(parse("ab start Review").unwrap())
        .result
        .unwrap();
    let mut ui = window(handle.clone());
    type_key(&mut ui, Key::Colon, ":");
    ui.step();
    ui.event(Event::Text(format!("save {}", path.display())));
    ui.key_press(Key::Enter);
    ui.run_steps(2);
    click(&mut ui, "Keep & Save");
    assert!(path.exists());
    assert!(handle.status().ab.is_none());
}

#[test]
fn tempo_shortcut_does_not_type_its_letter() {
    let mut harness = dirty_prompt();
    type_key(&mut harness, Key::T, "t");
    harness.step();
    harness.get(By::new().role(Role::TextInput).value("tempo set "));
}

#[test]
fn rename_shortcut_keeps_only_the_text_typed_after_it() {
    let mut harness = dirty_prompt();
    type_key(&mut harness, Key::N, "n");
    type_key(&mut harness, Key::B, "b");
    harness.step();
    harness.get(By::new().role(Role::TextInput).value("track rename t1 b"));
}

#[test]
fn timeline_command_prompt_keeps_a_typed_in_the_same_frame() {
    let mut harness = dirty_prompt();

    type_key(&mut harness, Key::Colon, ":");
    type_key(&mut harness, Key::A, "a");
    harness.step();

    harness.get(By::new().role(Role::TextInput).value("a"));
}

#[test]
fn save_shortcut_uses_the_picked_path_for_an_untitled_song() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("first save.ffp");
    let handle = silent_session();
    handle
        .execute(parse("track add Lead").unwrap())
        .result
        .unwrap();
    let picks = Picks::new([(save_picker(&handle), Some(path.clone()))]);
    let mut ui = window_with_picks(handle.clone(), picks.clone());
    ui.key_press_modifiers(Modifiers::CTRL, Key::S);
    ui.run_steps(2);
    assert!(picks.is_empty());
    assert!(!handle.status().dirty);
    assert_eq!(
        handle.status().project_path.as_deref(),
        Some(path.as_path())
    );
    assert_eq!(ff_core::Project::load(&path).unwrap(), *handle.snapshot());
}

#[test]
fn quitting_with_save_uses_the_picker_and_waits_for_a_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("saved on quit.ffp");
    let handle = silent_session();
    handle
        .execute(parse("track add Lead").unwrap())
        .result
        .unwrap();
    let picks = Picks::new([
        (save_picker(&handle), None),
        (save_picker(&handle), Some(path.clone())),
    ]);
    let mut ui = window_with_picks(handle.clone(), picks.clone());
    let close = |ui: &mut Harness<'_>| {
        ui.input_mut()
            .viewports
            .get_mut(&ViewportId::ROOT)
            .expect("root viewport exists")
            .events
            .push(ViewportEvent::Close);
        ui.step();
        ui.get_by_label("Unsaved changes:");
    };
    close(&mut ui);
    type_key(&mut ui, Key::S, "s");
    ui.step();
    ui.step();
    assert!(!handle.is_quitting());
    assert!(handle.status().dirty);
    assert!(ui.query(By::new().role(Role::TextInput)).is_none());

    close(&mut ui);
    click(&mut ui, "Save");
    assert!(picks.is_empty());
    assert!(handle.is_quitting());
    assert_eq!(ff_core::Project::load(&path).unwrap(), *handle.snapshot());
}

#[test]
fn open_shortcut_with_unsaved_changes_obeys_each_confirmation_choice() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("save me.ffp");
    let target = dir.path().join("open me.ffp");
    ff_core::Project::new("Open me").save(&target).unwrap();
    for (choice, open, save) in [
        ("Cancel", false, false),
        ("Discard", true, false),
        ("Save", true, true),
    ] {
        let handle = silent_session();
        handle
            .execute(parse("track add Lead").unwrap())
            .result
            .unwrap();
        let before = handle.snapshot();
        let picks = Picks::new(
            open.then(|| (FilePickerRequest::Open, Some(target.clone())))
                .into_iter()
                .chain(save.then(|| (save_picker(&handle), Some(original.clone())))),
        );
        let mut ui = window_with_picks(handle.clone(), picks.clone());
        ui.key_press_modifiers(Modifiers::CTRL, Key::O);
        ui.step();
        ui.get_by_label_contains("Unsaved changes");
        assert_eq!(*handle.snapshot(), *before);
        click(&mut ui, choice);
        ui.step();
        assert!(picks.is_empty());
        if open {
            wait_for_open(&mut ui);
            assert_eq!(
                handle.status().project_path.as_deref(),
                Some(target.as_path())
            );
            assert_eq!(handle.snapshot().tracks(), []);
        } else {
            assert_eq!(*handle.snapshot(), *before);
            assert!(handle.status().dirty);
        }
        assert_eq!(original.exists(), save);
        if save {
            assert_eq!(ff_core::Project::load(&original).unwrap(), *before);
        }
    }
}

#[test]
fn the_window_paints_and_ignores_song_input_during_open() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("Slow song.ffp");
    let source = dir.path().join("source.ffp");
    ff_core::Project::new("Slow song").save(&source).unwrap();
    let bytes = std::fs::read(source).unwrap();
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&target)
            .status()
            .unwrap()
            .success()
    );
    let (started, reading) = mpsc::channel();
    let (release, finish) = mpsc::channel();
    let fifo = target.clone();
    let writer = thread::spawn(move || {
        let mut file = std::fs::OpenOptions::new().write(true).open(fifo).unwrap();
        started.send(()).unwrap();
        // Let a synchronous regression return and fail the opening-label assertion.
        let _ = finish.recv_timeout(Duration::from_secs(2));
        file.write_all(&bytes).unwrap();
    });

    let handle = silent_session();
    let before = handle.snapshot();
    let mut ui = window_with_picks(
        handle.clone(),
        Picks::new([(FilePickerRequest::Open, Some(target.clone()))]),
    );
    ui.key_press_modifiers(Modifiers::CTRL, Key::O);
    ui.run_steps(2);
    reading.recv_timeout(Duration::from_secs(2)).unwrap();
    ui.get_by_label("Opening Slow song.ffp…");

    ui.key_press(Key::A);
    ui.key_press(Key::Space);
    ui.key_press_modifiers(Modifiers::CTRL, Key::O);
    ui.run_steps(3);
    ui.get_by_label("Opening Slow song.ffp…");
    assert_eq!(*handle.snapshot(), *before);

    release.send(()).unwrap();
    writer.join().unwrap();
    wait_for_open(&mut ui);
    assert_eq!(
        handle.status().project_path.as_deref(),
        Some(target.as_path())
    );
    assert!(handle.snapshot().tracks().is_empty());
    assert!(!handle.status().transport.playing);

    ui.key_press(Key::A);
    ui.step();
    assert_eq!(handle.snapshot().tracks().len(), 1);
}

#[test]
fn canceled_pickers_leave_a_dirty_song_alone() {
    let handle = silent_session();
    handle
        .execute(parse("track add Lead").unwrap())
        .result
        .unwrap();
    let before = handle.snapshot();
    let picks = Picks::new([
        (save_picker(&handle), None),
        (FilePickerRequest::Open, None),
        (FilePickerRequest::Open, None),
    ]);
    let mut ui = window_with_picks(handle.clone(), picks.clone());
    ui.key_press_modifiers(Modifiers::CTRL, Key::S);
    ui.step();
    for choice in ["Discard", "Save"] {
        ui.key_press_modifiers(Modifiers::CTRL, Key::O);
        ui.step();
        click(&mut ui, choice);
        assert!(handle.status().dirty);
        assert!(handle.status().project_path.is_none());
        assert_eq!(*handle.snapshot(), *before);
    }
    assert!(picks.is_empty());
}

fn saved_import_session(dir: &Path) -> ff_engine::SessionHandle {
    let handle = silent_session();
    handle
        .execute(parse("track add Lead").expect("valid track command"))
        .result
        .expect("note track");
    handle
        .execute(
            Command::Save {
                file: Some(dir.join("song.ffp").to_str().expect("test path").into()),
            }
            .into(),
        )
        .result
        .expect("saved test project");
    handle
}

#[test]
fn audio_picker_imports_at_the_cursor_on_a_track_added_in_the_same_frame() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("picked tone.wav");
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../ff-engine/tests/fixtures/tone-mono.wav");
    std::fs::copy(fixture, &path).unwrap();
    let handle = saved_import_session(dir.path());
    let picks = Picks::new([(FilePickerRequest::ImportAudio, Some(path))]);
    let mut ui = window_with_picks(handle.clone(), picks.clone());
    for key in [Key::ArrowRight, Key::ArrowRight] {
        ui.key_press(key);
        ui.step();
    }
    // Native key events can arrive together, before the view refreshes its selection.
    ui.input_mut().events.push(Event::Key {
        key: Key::A,
        physical_key: Some(Key::A),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::SHIFT,
    });
    type_key(&mut ui, Key::O, "o");
    ui.run_steps(2);

    assert!(picks.is_empty(), "O did not open the picker");
    let project = handle.snapshot();
    assert_eq!(project.tracks().len(), 2);
    let clips = project.track("t2").unwrap().clips();
    assert_eq!(clips.len(), 1);
    let clip = &clips[0];
    assert_eq!(clip.start(), Ticks::try_from(8.0).unwrap());
    assert_eq!(clip.audio().unwrap().file(), "picked tone.wav");
    ui.get_by_label_contains("Added clip c1 (picked tone.wav");
    assert!(ui.query(By::new().role(Role::TextInput)).is_none());
}

#[test]
fn audio_picker_creates_a_track_when_a_note_track_is_selected() {
    let dir = tempfile::tempdir().unwrap();
    let media =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../ff-engine/tests/fixtures/tone-stereo.flac");
    let handle = saved_import_session(dir.path());
    let picks = Picks::new([(FilePickerRequest::ImportAudio, Some(media))]);
    let mut ui = window_with_picks(handle.clone(), picks.clone());
    type_key(&mut ui, Key::O, "o");
    ui.run_steps(2);

    assert!(picks.is_empty(), "O did not open the picker");
    assert_eq!(handle.snapshot().track("t2").unwrap().clips().len(), 1);
}

#[test]
fn audio_picker_cancel_leaves_the_song_unchanged() {
    let handle = silent_session();
    let before = handle.snapshot();
    let depth = handle.status().undo_depth;
    let picks = Picks::new([(FilePickerRequest::ImportAudio, None)]);
    let mut ui = window_with_picks(handle.clone(), picks.clone());
    type_key(&mut ui, Key::O, "o");
    ui.run_steps(2);

    assert!(picks.is_empty(), "O did not open the picker");
    assert_eq!(*handle.snapshot(), *before);
    assert_eq!(handle.status().undo_depth, depth);
    assert!(!handle.status().dirty);
    assert!(ui.query(By::new().role(Role::TextInput)).is_none());
}

#[test]
fn clip_pitch_prompt_accepts_signed_cents_but_rejects_a_replaced_project() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("original.ffp");
    let replacement = dir.path().join("replacement.ffp");
    let media =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../ff-engine/tests/fixtures/tone-stereo.flac");
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let original = original.to_str().unwrap();
    let replacement = replacement.to_str().unwrap();
    for (name, args) in [
        ("save", vec![original]),
        ("audio import", vec![media.to_str().unwrap()]),
        ("audio pitch", vec!["c1", "-2", "--cents", "15"]),
        ("save", vec![]),
        ("audio pitch", vec!["c1", "-1", "--cents", "-30"]),
        ("save", vec![replacement]),
        ("open", vec![original]),
    ] {
        handle
            .execute(Command::parse_text(name, &args).unwrap().into())
            .result
            .unwrap();
    }

    let mut ui = window(handle.clone());
    ui.get_by_label_contains("t1 ").click();
    ui.step();
    // The header click clears the clip choice; the cursor picks the clip again.
    ui.key_press(Key::ArrowLeft);
    ui.step();
    ui.key_press(Key::Enter);
    ui.step();
    ui.get_by_label("-2 st").click();
    ui.run_steps(2);
    ui.get(
        By::new()
            .role(Role::TextInput)
            .value("audio pitch c1 -2 --cents 15"),
    );

    handle
        .execute(Command::parse_text("open", &[replacement]).unwrap().into())
        .result
        .unwrap();
    let before = handle.snapshot();
    let depth = handle.status().undo_depth;
    ui.event(Event::Text("-3 --cents -10".into()));
    ui.step();
    ui.key_press(Key::Enter);
    ui.step();
    assert_eq!(
        handle.snapshot(),
        before,
        "the stale prompt edited the replacement project"
    );
    assert_eq!(handle.status().undo_depth, depth);
    ui.get_by_label_contains("the project changed before the edit could be applied.");

    ui.key_press(Key::Escape);
    ui.step();
    ui.get_by_label("-1 st").click();
    ui.run_steps(2);
    ui.get(
        By::new()
            .role(Role::TextInput)
            .value("audio pitch c1 -1 --cents -30"),
    );
    ui.event(Event::Text("-1 --cents -25".into()));
    ui.step();
    ui.key_press(Key::Enter);
    ui.step();
    ui.get_by_label("-1 st");
    ui.get_by_label("-25 c");
    assert_eq!(
        handle
            .snapshot()
            .clip("c1")
            .unwrap()
            .1
            .audio()
            .unwrap()
            .pitch_cents(),
        -125
    );
    assert_eq!(handle.status().undo_depth, depth + 1);
}

#[test]
fn clip_swing_prompt_edits_the_grid_and_amount() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("swing.ffp");
    let media =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../ff-engine/tests/fixtures/tone-stereo.flac");
    let handle = silent_session();
    for (name, arg) in [("save", path.as_path()), ("audio import", media.as_path())] {
        handle
            .execute(
                Command::parse_text(name, &[arg.to_str().unwrap()])
                    .unwrap()
                    .into(),
            )
            .result
            .unwrap();
    }

    let mut ui = window(handle.clone());
    ui.get_by_label_contains("t1 ").click();
    ui.step();
    // The header click clears the clip choice; the cursor picks the clip again.
    ui.key_press(Key::ArrowLeft);
    ui.step();
    ui.key_press(Key::Enter);
    ui.step();
    let swing_pos = ui.get_by_label("Swing").rect().center();
    ui.event(Event::PointerMoved(swing_pos));
    for pressed in [true, false] {
        ui.event(Event::PointerButton {
            pos: swing_pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        ui.step();
    }
    ui.run_steps(2);
    ui.get(
        By::new()
            .role(Role::TextInput)
            .value("audio swing c1 --grid 1/16 --amount 0"),
    );
    ui.event(Event::Text("--grid 1/8 --amount 65".into()));
    ui.step();
    ui.key_press(Key::Enter);
    ui.step();
    ui.get_by_label("1/8");
    ui.get_by_label("65%");
    // Drag Swing pill downward to reduce swing amount in one undo step.
    let from = ui.get_by_label("65%").rect().center();
    let to = from + egui::vec2(0.0, 8.0);
    ui.event(Event::PointerMoved(from));
    ui.event(Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    ui.step();
    ui.event(Event::PointerMoved(to));
    ui.step();
    ui.event(Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    ui.run_steps(2);
    assert_eq!(
        handle
            .snapshot()
            .clip("c1")
            .unwrap()
            .1
            .audio()
            .unwrap()
            .swing()
            .unwrap()
            .amount
            .to_bits(),
        55.0_f64.to_bits()
    );
    ui.get_by_label("55%");
}

#[test]
fn terminal_only_commands_are_not_available_in_the_prompt() {
    let mut harness = dirty_prompt();
    for command in [
        "launcher",
        "launcher install",
        "launcher remove",
        "skill",
        "skill install",
    ] {
        harness.event(Event::Text(":".into()));
        harness.step();
        harness.event(Event::Text(command.into()));
        harness.key_press(Key::Enter);
        harness.step();
        harness.get_by_label_contains(&format!("{command} is not available in the window prompt"));
        harness.key_press(Key::Escape);
        harness.step();
    }
}

#[test]
fn prompt_shows_measured_key_in_the_result_overlay() {
    let dir = tempfile::tempdir_in(".").unwrap();
    let file = Path::new(dir.path().file_name().unwrap()).join("take.wav");
    let handle = silent_session();
    handle
        .execute(parse("track add Lead").unwrap())
        .result
        .unwrap();
    for (beat, chord) in [
        (0, ["E3", "B3", "G4"]),
        (2, ["A3", "C4", "E4"]),
        (4, ["B3", "D4", "F#4"]),
        (6, ["E3", "B3", "G4"]),
    ] {
        for note in chord {
            let edit = format!("note add t1 {note} {beat} 2");
            handle.execute(parse(&edit).unwrap()).result.unwrap();
        }
    }
    let render = format!("render {} --tail 0", file.display());
    handle.execute(parse(&render).unwrap()).result.unwrap();

    let mut harness = window(handle.clone());
    harness.event(Event::Text(":".into()));
    harness.step();
    harness.event(Event::Text(format!("audio scale {}", file.display())));
    harness.key_press(Key::Enter);
    harness.step();
    harness.get_by_label("Command output");
    let output = harness.get_by_label_contains("\"name\": \"E minor\"");
    let report: serde_json::Value =
        serde_json::from_str(&output.accesskit_node().value().unwrap()).unwrap();
    assert_eq!(report["file"], "take.wav");
    assert!(report["confidence"].as_f64().unwrap() >= 0.3, "{report}");
    assert!(
        report["tuning_cents"].as_i64().unwrap().abs() <= 4,
        "{report}"
    );
    assert_eq!(report["alternatives"].as_array().unwrap().len(), 3);

    for line in [
        format!("save {}", file.with_file_name("song.ffp").display()),
        format!("audio import {}", file.display()),
        "scale set D major".into(),
    ] {
        handle.execute(parse(&line).unwrap()).result.unwrap();
    }
    harness.key_press(Key::Escape);
    harness.step();
    harness.event(Event::Text(":".into()));
    harness.step();
    harness.event(Event::Text("scale match c2".into()));
    harness.key_press(Key::Enter);
    harness.step();
    harness.get_by_label_contains("E minor → D major");
    assert!(harness.query_by_label_contains("Added clip").is_none());
}

#[test]
fn prompt_shows_measured_fundamental_in_the_result_overlay() {
    let handle = silent_session();
    handle
        .execute(parse("track add Lead --patch factory:init").unwrap())
        .result
        .unwrap();
    let mut harness = window(handle);
    harness.event(Event::Text(":".into()));
    harness.step();
    harness.event(Event::Text("tune detect t1".into()));
    harness.key_press(Key::Enter);
    harness.step();
    harness.get_by_label("Command output");
    for text in ["261.", " Hz", "C4", "cents", "confidence"] {
        harness.get_by_label_contains(text);
    }
    assert!(harness.query_by_label_contains("Added track").is_none());
}

#[test]
fn prompt_shows_the_resolved_tune_in_the_result_overlay() {
    let handle = silent_session();
    for line in [
        "kit new beats",
        "kit pad set beats C2 factory:init",
        "track add Drums --patch beats",
        "scale set D minor",
    ] {
        handle.execute(parse(line).unwrap()).result.unwrap();
    }
    let mut harness = window(handle);
    harness.event(Event::Text(":".into()));
    harness.step();
    harness.event(Event::Text("tune set t1 --pad C2".into()));
    harness.key_press(Key::Enter);
    harness.step();
    harness.get_by_label("Command output");
    harness.get_by_label_contains("t1 (pad C2): 261.");
    harness.get_by_label_contains("→ D4 (+200 cents; pad pitch D4)");
    assert!(harness.query_by_label_contains("Added track").is_none());
}

#[test]
fn prompt_shows_all_scale_report_rows_and_the_detected_key() {
    let handle = silent_session();
    for line in [
        "scale set D minor",
        "track add Bass",
        "clip add t1 0 8",
        "note add t1 D4 0 4",
        "note add t1 F4 4 2",
        "note add t1 A4 6 1",
        "track add Empty --audio",
    ] {
        handle.execute(parse(line).unwrap()).result.unwrap();
    }
    let mut harness = window(handle);
    for (command, expected) in [
        ("scale detect c1", &["c1 (t1): D minor, confidence"][..]),
        (
            "scale report",
            &[
                "t1: D minor, confidence",
                "c1 (t1): D minor, confidence",
                "t2: no key detected",
                "Overall: D minor (confidence",
            ][..],
        ),
    ] {
        harness.event(Event::Text(":".into()));
        harness.step();
        harness.event(Event::Text(command.into()));
        harness.key_press(Key::Enter);
        harness.step();
        harness.get_by_label("Command output");
        for text in expected {
            harness.get_by_label_contains(text);
        }
        harness.key_press(Key::Escape);
        harness.step();
    }
}

#[test]
fn prompt_shows_scale_check_and_fix_details() {
    let handle = silent_session();
    for line in [
        "scale set C major",
        "track add Lead",
        "note add t1 C#4 0 1",
        "note add t1 E4 1 1",
    ] {
        handle.execute(parse(line).unwrap()).result.unwrap();
    }
    let mut harness = window(handle);
    for (command, expected) in [
        (
            "scale check t1",
            &["\"note\": \"n1\"", "\"down\": \"C4\""][..],
        ),
        (
            "scale fix t1 n1 n2 --round up",
            &["\"note\": \"n1\"", "\"to\": \"D4\"", "\"n2\""][..],
        ),
    ] {
        harness.event(Event::Text(":".into()));
        harness.step();
        harness.event(Event::Text(command.into()));
        harness.key_press(Key::Enter);
        harness.step();
        harness.get_by_label("Command output");
        for text in expected {
            harness.get_by_label_contains(text);
        }
        harness.key_press(Key::Escape);
        harness.step();
    }
}

#[test]
fn prompt_executes_one_undoable_edit_and_keeps_errors() {
    let handle = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .unwrap();
    let before = handle.snapshot().tempo();
    let mut app = None;
    let mut harness = Harness::new_ui(|ui| {
        app.get_or_insert_with(|| {
            App::new(
                ui.ctx(),
                handle.clone(),
                UiOptions {
                    parse_line: parse,
                    controller: None,
                },
            )
        })
        .show(ui);
    });
    harness.event(Event::Text(":".into()));
    harness.step();
    harness.event(Event::Text("tempo set 9000".into()));
    harness.key_press(Key::Enter);
    harness.step();
    harness.get(By::new().role(Role::TextInput).value("tempo set 9000"));
    harness.get_by_label_contains("tempo must be from 20 to 400 BPM");
    assert_eq!(handle.status().undo_depth, 0);
    harness.key_press(Key::Escape);
    harness.step();
    harness.event(Event::Text(":".into()));
    harness.step();
    harness.event(Event::Text("tempo set 90".into()));
    harness.key_press(Key::Enter);
    harness.step();
    assert!((handle.snapshot().tempo() - 90.0).abs() < f64::EPSILON);
    assert_eq!(handle.status().undo_depth, 1);
    handle.execute(Command::Undo.into()).result.unwrap();
    assert!((handle.snapshot().tempo() - before).abs() < f64::EPSILON);

    harness.event(Event::Text(":".into()));
    harness.step();
    harness.key_press(Key::ArrowUp);
    harness.step();
    harness.get(By::new().role(Role::TextInput).value("tempo set 90"));
    harness.key_press(Key::ArrowDown);
    harness.step();
    harness.event(Event::Text("-p x.ffp state".into()));
    harness.key_press(Key::Enter);
    harness.step();
    harness.get(By::new().role(Role::TextInput).value("-p x.ffp state"));
    harness.get_by_label_contains("-p is not available in the window prompt");
    harness.key_press(Key::Escape);
    harness.step();
    harness.key_press(Key::Colon);
    harness.step();
    harness.event(Event::Text("state".into()));
    harness.key_press(Key::Enter);
    harness.step();
    harness.get_by_label("Command output");
    harness.key_press(Key::Escape);
    harness.step();
    assert!(harness.query_by_label("Command output").is_none());
}
