//! Check both sides of the real-time allocation contract.
#![forbid(unsafe_code)]

#[path = "support/engine.rs"]
mod engine;
#[path = "support/hum.rs"]
mod hum;
#[path = "support/plugin.rs"]
mod plugin;

use std::{
    env,
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

use allocation_counter::measure;
use ff_clap::{AUTOMATION_EVENTS, BlockTime, NoteEdge, ParamEdge, prepare_live_instrument};
use ff_core::{Command, Document, Project, Ticks};
use ff_dsp::{AudioPool, HumSpan, live_changes};
use ff_engine::live::{EngineInput, HumWorker, LiveEngine, TransportCommand};

fn edit(document: &mut Document, name: &str, args: &[&str]) {
    document
        .execute(Command::parse_text(name, args).expect("valid test command"))
        .expect("valid test edit");
}

fn process(engine: &mut LiveEngine, out: &mut [f32]) {
    assert_no_allocation(|| engine.process(out));
}

fn assert_no_allocation(block: impl FnOnce()) {
    let count = measure(block);
    assert_eq!(count.count_total, 0, "allocation in callback");
    // With no allocations, a free can only decrease the net count.
    assert_eq!(count.count_current, 0, "free in callback");
}

#[test]
fn history_does_not_allocate_when_drained_or_when_overflowing() {
    let (live, mut input) = engine::new(&Project::new("master history"), 48_000);
    let mut live = live.with_history(&mut input);
    input.transport(TransportCommand::Play);
    let mut out = [0.0; 512];
    for _ in 0..4 {
        process(&mut live, &mut out);
        input.reclaim();
    }
    for _ in 0..400 {
        process(&mut live, &mut out);
    }
    input.reclaim();
    process(&mut live, &mut out);
}

#[test]
fn count_in_starts_the_take_without_allocating_in_the_callback() {
    let mut doc = Document::new(Project::new("count-in"));
    edit(&mut doc, "tempo set", &["120"]);
    edit(&mut doc, "track add", &["lead"]);
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    input.count_in(true);
    assert!(input.record());
    let mut out = [0.0; 512];
    for _ in 0..375 {
        process(&mut live, &mut out);
    }
    assert!(input.status().playing);
    input.transport(TransportCommand::Stop);
    process(&mut live, &mut out);
}

#[test]
fn hosted_callback_bounds_dense_edges_and_retires_without_allocating() {
    if !plugin::in_fixture("hosted_callback_bounds_dense_edges_and_retires_without_allocating") {
        return;
    }
    let mut doc = Document::new(Project::new("dense CLAP"));
    edit(&mut doc, "tempo set", &["187.5"]);
    edit(&mut doc, "master limiter", &["off"]);
    edit(&mut doc, "track add", &["synth"]);
    edit(&mut doc, "track plugin", &["t1", "ff.fixture"]);
    for (count, start, length) in [
        (128, "0", "0.001041667"),
        (128, "0.001041667", "0.002083333"),
        (129, "0.002083333", "0.001041667"),
        (1, "0.004166667", "0.25"),
    ] {
        for _ in 0..count {
            edit(
                &mut doc,
                "note add",
                &["t1", "60", start, length, "--vel", "1"],
            );
        }
    }
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    assert_eq!(ff_clap::fixture_instances(), (1, 0));
    input.transport(TransportCommand::Play);
    let mut out = [[0.0; 2]; 257];
    process(&mut live, out.as_flattened_mut());
    assert_eq!(live.plugin_overloads(), 1);
    assert_eq!(ff_clap::FIXTURE_RESETS.load(Ordering::Relaxed), 1);
    // The counted audio callback requested a main callback in start_processing.
    // It must arrive without another audio block, a UI tick or retirement.
    let deadline = Instant::now() + Duration::from_secs(2);
    while ff_clap::FIXTURE_CALLBACKS.load(Ordering::Relaxed) == 0 {
        assert!(
            Instant::now() < deadline,
            "audio-role request did not reach the owner"
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert!(out[48..80].iter().all(|frame| frame[0] > 0.9));
    assert!(out[80..112].iter().all(|frame| frame[0].to_bits() == 0));
    assert!(out[112..].iter().all(|frame| frame[0] > 0.0));

    input.transport(TransportCommand::Stop);
    process(&mut live, out.as_flattened_mut());
    assert_eq!(out[48][0].to_bits(), (1.0_f32 / 128.0).to_bits());
    assert!(out[51..].iter().all(|frame| frame[0].to_bits() == 0));
    input.reset(&Project::new("replacement"));
    process(&mut live, out.as_flattened_mut());
    assert_eq!(ff_clap::FIXTURE_STOPS.load(Ordering::Relaxed), 1);
    assert_eq!(ff_clap::FIXTURE_DEACTIVATIONS.load(Ordering::Relaxed), 0);
    assert_eq!(ff_clap::fixture_instances(), (1, 0));
    input.reclaim();
    assert_eq!(ff_clap::FIXTURE_CALLBACKS.load(Ordering::Relaxed), 1);
    assert_eq!(ff_clap::FIXTURE_DEACTIVATIONS.load(Ordering::Relaxed), 1);
    assert_eq!(ff_clap::fixture_instances(), (1, 1));
}

#[test]
fn a_full_parameter_queue_and_automation_budget_do_not_allocate() {
    if !plugin::in_fixture("a_full_parameter_queue_and_automation_budget_do_not_allocate") {
        return;
    }
    let mut instrument = prepare_live_instrument("ff.fixture", 48_000, 1, None).unwrap();
    let state = instrument.state_handle();
    for _ in 0..64 {
        assert!(state.queue_param(1, 0.25).unwrap());
    }
    let time = BlockTime {
        frame: 0,
        beat: 0.0,
        tempo: 120.0,
        playing: true,
    };
    let note = NoteEdge {
        frame: 0,
        id: 0,
        key: 60,
        velocity: Some(127),
    };
    let automation = [ParamEdge {
        frame: 63,
        id: 1,
        value: 0.75,
    }; AUTOMATION_EVENTS];
    let mut pending = automation.as_slice();
    assert_no_allocation(|| {
        assert!(
            instrument
                .process_live(time, 0, 64, &[note], &mut pending, false)
                .unwrap()
        );
    });
    assert!(pending.is_empty());
    assert_eq!(instrument.sample(0), [0.25; 2]);
    assert_eq!(instrument.sample(63), [0.75; 2]);
}

#[test]
fn a_live_effect_parameter_edit_does_not_allocate_in_the_callback() {
    if !plugin::in_fixture("a_live_effect_parameter_edit_does_not_allocate_in_the_callback") {
        return;
    }
    let mut doc = Document::new(Project::new("CLAP effect edit"));
    edit(&mut doc, "track add", &["lead"]);
    edit(
        &mut doc,
        "track insert add",
        &["t1", "clap", "--plugin", "ff.effect"],
    );
    let (mut live, input) = engine::new(doc.project(), 48_000);
    let state = input.effect_state_handle("i1").unwrap().clone();
    let edit = thread::spawn(move || {
        state.edit_param(ff_clap::Edit::Param {
            id: 2,
            value: ff_clap::ParamValue::Plain(0.25),
        })
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    while !edit.is_finished() {
        process(&mut live, &mut [0.0; 128]);
        assert!(
            Instant::now() < deadline,
            "edit never reached the audio callback"
        );
        thread::sleep(Duration::from_millis(1));
    }
    let ff_clap::LiveEdit::Applied { param, .. } = edit.join().unwrap().unwrap() else {
        panic!("the callback must apply the edit without a state load");
    };
    assert_eq!(param.value.to_bits(), 0.25_f64.to_bits());
}

#[test]
fn replacing_and_seeking_hosted_parameter_lanes_does_not_allocate() {
    if !plugin::in_fixture("replacing_and_seeking_hosted_parameter_lanes_does_not_allocate") {
        return;
    }
    let mut doc = Document::new(Project::new("CLAP automation"));
    edit(&mut doc, "master limiter", &["off"]);
    edit(&mut doc, "track add", &["synth"]);
    edit(&mut doc, "track plugin", &["t1", "ff.fixture"]);
    for beat in ["0", "2"] {
        edit(
            &mut doc,
            "note add",
            &["t1", "C4", beat, "1", "--vel", "127"],
        );
    }
    let set = |doc: &mut Document, beat, level| {
        let command = Command::parse_text("automation set", &["t1", "param:1", beat, level])
            .expect("valid parameter lane edit");
        ff_engine::execute_edit(doc, command, None).expect("prepare fixture lane");
    };
    set(&mut doc, "0", "0.25");
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    input.transport(TransportCommand::Play);
    let mut out = [0.0; 256];
    process(&mut live, &mut out);
    let first = out[96];
    set(&mut doc, "0", "0.5");
    set(&mut doc, "2", "0.75");
    input.update(doc.project());
    process(&mut live, &mut out);
    assert_eq!(first.to_bits(), 0.25_f32.to_bits());
    assert!(out[96] > first);
    input.reclaim();
    input.transport(TransportCommand::Seek(Ticks::try_from(2.0).unwrap()));
    process(&mut live, &mut out);
    assert_eq!(out[96].to_bits(), 0.75_f32.to_bits());
}

#[test]
fn hosted_revision_load_changes_a_held_note_without_callback_allocations() {
    if !plugin::in_fixture("hosted_revision_load_changes_a_held_note_without_callback_allocations")
    {
        return;
    }
    let mut doc = Document::new(Project::new("CLAP revision"));
    edit(&mut doc, "master limiter", &["off"]);
    edit(&mut doc, "track add", &["synth"]);
    edit(&mut doc, "track plugin", &["t1", "ff.fixture"]);
    let set = |doc: &mut Document, value: &str| {
        let command = Command::parse_text("plugin param set", &["t1", "Level", value])
            .expect("valid parameter edit");
        ff_engine::execute_edit(doc, command, None).expect("prepare fixture state");
    };
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    let mut midi = input.midi_router();
    midi.handle(&[0x90, 60, 127]);
    let mut out = [0.0; 128];
    process(&mut live, &mut out);
    let before = out[96];
    assert!(before > 0.0);

    set(&mut doc, "0.25");
    ff_clap::FIXTURE_FAIL_LOAD.store(1, Ordering::Release);
    input.update(doc.project());
    assert_eq!(input.plugin_error("t1").unwrap().code(), "clap_state_load");
    process(&mut live, &mut out);
    assert_eq!(out[96].to_bits(), before.to_bits());

    input.update(doc.project());
    assert!(input.plugin_error("t1").is_none());
    process(&mut live, &mut out);
    assert_eq!(out[96].to_bits(), (before * 0.25).to_bits());
    assert_eq!(ff_clap::FIXTURE_STOPS.load(Ordering::Relaxed), 0);
    assert_eq!(ff_clap::fixture_instances(), (2, 1));
}

#[test]
fn hosted_restart_does_not_deliver_old_note_offs_to_the_new_processor() {
    if !plugin::in_fixture("hosted_restart_does_not_deliver_old_note_offs_to_the_new_processor") {
        return;
    }
    let root = PathBuf::from(env::var_os("FF_TEST_CLAP_SYSTEM_ROOT").unwrap());
    std::fs::write(root.join("fixture-events.clap"), b"").unwrap();
    let (socket, _peer) = UnixStream::pair().unwrap();
    let _events = ff_clap::fixture_socket(socket, true);
    let mut doc = Document::new(Project::new("CLAP restart"));
    edit(&mut doc, "master limiter", &["off"]);
    edit(&mut doc, "track add", &["synth"]);
    edit(&mut doc, "track plugin", &["t1", "ff.fixture.events"]);
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    let mut midi = input.midi_router();
    let mut out = [0.0; 128];
    midi.handle(&[0x90, 60, 100]);
    process(&mut live, &mut out);
    assert!(out[96] > 0.0, "the original processor sounded the note");
    let deadline = Instant::now() + Duration::from_secs(2);
    while ff_clap::FIXTURE_CALLBACKS.load(Ordering::Relaxed) == 0 {
        assert!(
            Instant::now() < deadline,
            "owner received the audio-side request"
        );
        thread::sleep(Duration::from_millis(1));
    }
    let processed = ff_clap::FIXTURE_LIVE_FRAMES.load(Ordering::Relaxed);
    while ff_clap::FIXTURE_LIVE_FRAMES.load(Ordering::Relaxed) == processed {
        assert!(Instant::now() < deadline, "restarted processor resumed");
        process(&mut live, &mut out);
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(ff_clap::FIXTURE_DEACTIVATIONS.load(Ordering::Relaxed), 1);
    midi.handle(&[0x80, 60, 0]);
    process(&mut live, &mut out);
    midi.handle(&[0x90, 62, 100]);
    process(&mut live, &mut out);
    assert!(
        out[96] > 0.0,
        "a stale release must not fail the restarted track"
    );
}

#[test]
fn hosted_fade_survives_a_full_retirement_ring() {
    if !plugin::in_fixture("hosted_fade_survives_a_full_retirement_ring") {
        return;
    }
    let mut doc = Document::new(Project::new("CLAP fade"));
    edit(&mut doc, "track add", &["synth"]);
    edit(&mut doc, "track plugin", &["t1", "ff.fixture"]);
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    let mut midi: Vec<_> = (0..128).map(|_| input.midi_router()).collect();
    midi[0].handle(&[0x90, 126, 60]); // Fixture has a tail after this key's release.
    let mut out = [[0.0; 2]; 600];
    process(&mut live, out[..64].as_flattened_mut());
    assert!(out[48][0] > 0.4);
    edit(&mut doc, "track patch", &["t1", "factory:init"]);
    input.update(doc.project());
    drop(midi); // Fill the remaining return slots at the same boundary as the swap.
    let frames = ff_clap::FIXTURE_LIVE_FRAMES.load(Ordering::Relaxed);
    process(&mut live, out[..1].as_flattened_mut());
    assert_eq!(
        ff_clap::FIXTURE_LIVE_FRAMES.load(Ordering::Relaxed),
        frames + 1
    );
    assert_eq!(ff_clap::FIXTURE_STOPS.load(Ordering::Relaxed), 0);
    process(&mut live, out.as_flattened_mut());
    assert_eq!(
        ff_clap::FIXTURE_LIVE_FRAMES.load(Ordering::Relaxed),
        frames + 480
    );
    assert!(out[47][0] > 0.0, "mix the old processor's release");
    assert_eq!(ff_clap::FIXTURE_STOPS.load(Ordering::Relaxed), 1);
    assert_eq!(ff_clap::FIXTURE_DEACTIVATIONS.load(Ordering::Relaxed), 0);
    assert_eq!(ff_clap::fixture_instances(), (1, 0));
    process(&mut live, out.as_flattened_mut());
    input.reclaim(); // Return queue had no room for the stopped processor.
    assert_eq!(ff_clap::fixture_instances(), (1, 0));
    process(&mut live, out.as_flattened_mut());
    input.reclaim();
    assert_eq!(ff_clap::FIXTURE_DEACTIVATIONS.load(Ordering::Relaxed), 1);
    assert_eq!(ff_clap::fixture_instances(), (1, 1));

    doc.undo().unwrap();
    edit(&mut doc, "tempo set", &["187.5"]);
    edit(&mut doc, "loop set", &["0", "0.016666667"]);
    edit(&mut doc, "loop on", &[]);
    input.reset(doc.project());
    let mut midi = input.midi_router();
    assert!(input.record());
    process(&mut live, out[..96].as_flattened_mut());
    midi.handle(&[0x90, 60, 90]);
    process(&mut live, out[..32].as_flattened_mut());
    midi.handle(&[0x80, 60, 0]);
    process(&mut live, out[..32].as_flattened_mut());
    process(&mut live, out[..176].as_flattened_mut()); // Wrap and start the preview.
    assert!(input.commit_recording(&mut doc).unwrap());
    process(&mut live, out[..128].as_flattened_mut()); // Adopt its gate.
    assert!(out[32][0] > 0.6);
    input.reclaim();
    drop(live);
    drop(input);
    assert_eq!(ff_clap::fixture_instances(), (2, 2));

    // A rebuilt stream prepares a new processor at its own rate after shutdown.
    let (mut live, mut input) = engine::new(doc.project(), 44_100);
    input.transport(TransportCommand::Play);
    process(&mut live, out.as_flattened_mut());
    assert!(out.iter().any(|frame| frame[0] > 0.6));
    drop(live);
    assert_eq!(ff_clap::FIXTURE_STOPS.load(Ordering::Relaxed), 3);
    assert_eq!(ff_clap::FIXTURE_DEACTIVATIONS.load(Ordering::Relaxed), 3);
    assert_eq!(ff_clap::fixture_instances(), (3, 3));
}

#[test]
fn midi_waits_for_its_project_when_a_reset_is_queued() {
    if !plugin::in_fixture("midi_waits_for_its_project_when_a_reset_is_queued") {
        return;
    }
    let mut doc = Document::new(Project::new("CLAP reset"));
    edit(&mut doc, "track add", &["keys"]);
    edit(&mut doc, "track plugin", &["t1", "ff.fixture"]);
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    let mut midi = input.midi_router();
    midi.handle(&[0x90, 127, 60]); // The fixture rejects this key if a stale event reaches it.
    input.reset(doc.project());
    input.reset(doc.project()); // The second reset waits for the first one's return fence.
    midi.handle(&[0x90, 60, 60]);
    let mut out = [[0.0; 2]; 128];
    process(&mut live, out.as_flattened_mut());
    assert!(
        out.as_flattened()
            .iter()
            .all(|sample| sample.to_bits() == 0)
    );
    assert_eq!(
        ff_clap::FIXTURE_STOPS.load(Ordering::Relaxed),
        0,
        "no stale key reached the intermediate processor"
    );
    input.reclaim();
    process(&mut live, out.as_flattened_mut());
    assert_eq!(out[48][0].to_bits(), (60.0_f32 / 127.0).to_bits());
}

#[test]
fn track_layout_stops_only_the_removed_hosted_processor() {
    if !plugin::in_fixture("track_layout_stops_only_the_removed_hosted_processor") {
        return;
    }
    let mut doc = Document::new(Project::new("CLAP layout"));
    edit(&mut doc, "track add", &["synth"]);
    edit(&mut doc, "track plugin", &["t1", "ff.fixture"]);
    edit(&mut doc, "note add", &["t1", "60", "0", "1"]);
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    input.transport(TransportCommand::Play);
    let mut out = [0.0; 128];
    process(&mut live, &mut out);

    edit(&mut doc, "track add", &["bass"]);
    input.update(doc.project());
    process(&mut live, &mut out);
    let after_add = ff_clap::FIXTURE_STOPS.load(Ordering::Relaxed);

    edit(&mut doc, "track remove", &["t1"]);
    input.update(doc.project());
    process(&mut live, &mut out);
    let after_remove = ff_clap::FIXTURE_STOPS.load(Ordering::Relaxed);
    assert_eq!((after_add, after_remove), (0, 1));
    assert_eq!(ff_clap::fixture_instances(), (1, 0));
    input.reclaim();
    assert_eq!(ff_clap::FIXTURE_DEACTIVATIONS.load(Ordering::Relaxed), 1);
    assert_eq!(ff_clap::fixture_instances(), (1, 1));
}

#[test]
fn reusing_an_undone_track_number_does_not_inherit_live_state() {
    if !plugin::in_fixture("reusing_an_undone_track_number_does_not_inherit_live_state") {
        return;
    }
    let mut doc = Document::new(Project::new("track identity"));
    edit(&mut doc, "track add", &["keeper"]);
    edit(&mut doc, "track plugin", &["t1", "ff.fixture"]);
    edit(&mut doc, "track volume", &["t1", "-12"]);
    edit(&mut doc, "track add", &["old t2"]);
    edit(&mut doc, "track plugin", &["t2", "ff.fixture"]);
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    assert!(input.arm("t2"));
    live.process(&mut []);

    doc.undo().unwrap();
    doc.undo().unwrap();
    edit(&mut doc, "track add", &["new t2"]);
    edit(&mut doc, "track plugin", &["t2", "ff.fixture"]);
    input.update(doc.project());
    assert_eq!(input.armed(), Some("t1"));
    let mut midi = input.midi_router();
    midi.handle(&[0x90, 60, 127]);
    let mut out = [[0.0; 2]; 128];
    process(&mut live, out.as_flattened_mut());
    assert!((out[127][0] - 10.0_f32.powf(-12.0 / 20.0)).abs() < 0.000_1);
    assert_eq!(ff_clap::fixture_instances(), (3, 0));
    input.reclaim();
    assert_eq!(ff_clap::fixture_instances(), (3, 1));
}

#[test]
fn moving_full_hosted_chord_to_playhead_preserves_its_gates() {
    if !plugin::in_fixture("moving_full_hosted_chord_to_playhead_preserves_its_gates") {
        return;
    }
    let mut doc = Document::new(Project::new("full CLAP chord"));
    edit(&mut doc, "tempo set", &["187.5"]);
    edit(&mut doc, "master limiter", &["off"]);
    edit(&mut doc, "track add", &["synth"]);
    edit(&mut doc, "track plugin", &["t1", "ff.fixture"]);
    for _ in 0..128 {
        edit(&mut doc, "note add", &["t1", "60", "0", "1", "--vel", "1"]);
    }
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    input.transport(TransportCommand::Play);
    let mut out = [[0.0; 2]; 64];
    process(&mut live, out.as_flattened_mut());
    edit(&mut doc, "clip move", &["c1", "0.004166667"]);
    input.update(doc.project());
    process(&mut live, out.as_flattened_mut());
    assert_eq!(live.plugin_overloads(), 0);
    assert!(out.iter().all(|frame| frame[0] > 0.9));
}

#[test]
fn callback_neither_allocates_nor_frees_with_edit_and_recording_traffic() {
    let mut document = Document::new(Project::new("realtime"));
    edit(&mut document, "track add", &["lead"]);
    edit(&mut document, "note add", &["t1", "C4", "0", "8"]);
    edit(&mut document, "loop set", &["0", "4"]);
    edit(&mut document, "loop on", &[]);
    let base = document.project().clone();
    edit(&mut document, "track volume", &["t1", "-6"]);
    edit(&mut document, "note add", &["t1", "E4", "1", "1"]);
    let value = document.project().clone();
    edit(&mut document, "track patch", &["t1", "sub-bass"]);
    let patch = document.project().clone();
    edit(&mut document, "track add", &["keys", "--patch", "keys"]);
    let layout = document.project().clone();

    let (mut engine, mut input) = engine::new(&base, 48_000);
    let mut midi = input.midi_router();
    let mut out = [0.0; 128];
    input.click(true);
    assert!(input.record());
    // At 120 BPM and 48 kHz, four beats are 1,500 blocks of 64 frames.
    // Offset the blocks by 32 frames so each wrap starts a preview mid-callback.
    process(&mut engine, &mut out[..64]);
    let mut take = Document::new(base.clone());
    for (pitch, publish) in [(67, true), (72, false)] {
        midi.handle(&[0x90, pitch, 90]);
        for _ in 0..1_500 {
            process(&mut engine, &mut out);
        }
        midi.handle(&[0x80, pitch, 0]);
        if publish {
            // The next counted callback hands the sounding preview to the schedule.
            assert!(input.commit_recording(&mut take).unwrap());
        } else {
            // Without the armed track the commit fails and queues a preview discard.
            let mut missing_track = Document::new(Project::new("missing track"));
            let error = input.commit_recording(&mut missing_track).unwrap_err();
            assert_eq!(error.code(), "unknown_track");
        }
    }
    assert!(input.record());
    process(&mut engine, &mut out); // Applies the discard and ends the take.
    assert!(!input.commit_recording(&mut take).unwrap());

    for i in 0..10_000 {
        if i % 16 == 0 {
            let project = [&base, &value, &patch, &layout][i / 16 % 4];
            input.update(project);
        }
        if i % 2 == 0 {
            midi.handle(&[0x90, 67, 90]);
        } else {
            midi.handle(&[0x80, 67, 0]);
        }
        process(&mut engine, &mut out);
        input.reclaim();
    }
}

#[test]
fn callback_neither_allocates_nor_frees_with_hum_edges_saturation_and_reset() {
    let mut doc = Document::new(Project::new("realtime hum"));
    edit(&mut doc, "patch new", &["direct"]);
    edit(&mut doc, "cable add", &["direct", "note.vel", "out.in"]);
    edit(&mut doc, "track add", &["lead", "--patch", "direct"]);
    let (mut engine, mut input) = engine::new(doc.project(), 48_000);
    let mut worker = input.enable_hum().unwrap();
    let clock = worker.clock();
    let mut out = [0.0; 4096];
    assert!(input.record());
    process(&mut engine, &mut out);
    let mut first_frame = 0;
    let mut send = |worker: &mut HumWorker, samples: &[f32]| {
        worker.push(
            clock.stamp().expect("acknowledged"),
            HumSpan {
                generation: 0,
                first_frame,
                rate: 44_100,
                discontinuity: false,
                samples,
            },
        );
        first_frame += samples.len() as u64;
    };
    let tone = hum::tone(69);
    let silence = &hum::REST;
    for _ in 0..16 {
        send(&mut worker, &tone);
        send(&mut worker, silence);
    }
    assert_eq!(worker.dropped(), 0);
    process(&mut engine, &mut out); // All 32 edges and their recorder slots.
    send(&mut worker, &tone);
    process(&mut engine, &mut out);
    assert!(out[4095].abs() > 0.1);
    send(&mut worker, silence);
    for _ in 0..16 {
        send(&mut worker, &tone);
        send(&mut worker, silence);
    }
    assert_eq!(worker.dropped(), 1);
    process(&mut engine, &mut out); // Overflow releases without a new block.
    assert!(out[4095].abs() < f32::EPSILON);
    send(&mut worker, &tone);
    process(&mut engine, &mut out);
    assert!(out[4095].abs() > 0.1);
    send(&mut worker, silence);
    send(&mut worker, &tone);
    input.reset(&Project::new("replacement"));
    process(&mut engine, &mut out);
    assert!(out[4095].abs() < f32::EPSILON);
    drop(worker);
    process(&mut engine, &mut out);
    input.reclaim();
}

#[test]
fn callback_neither_allocates_nor_frees_when_replacing_sampler_pcm() {
    for kit in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.ffp");
        let fixture = |name| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(name)
        };
        let mut doc = Document::new(Project::new("realtime sampler"));
        edit(&mut doc, "patch new", &["mypad"]);
        edit(&mut doc, "block add", &["mypad", "sampler"]);
        edit(&mut doc, "cable add", &["mypad", "sampler1.out", "out.in"]);
        edit(
            &mut doc,
            "block set",
            &["mypad", "sampler1.sample", "sample.wav"],
        );
        let assignment = if kit {
            edit(&mut doc, "kit new", &["beats"]);
            edit(&mut doc, "kit pad set", &["beats", "60", "mypad"]);
            "beats"
        } else {
            "mypad"
        };
        edit(&mut doc, "track add", &["lead", "--patch", assignment]);
        std::fs::copy(fixture("tone-mono.wav"), path.with_file_name("sample.wav")).unwrap();
        let (mut engine, mut input) =
            LiveEngine::new_with_audio(doc.project(), 48_000, Arc::default(), Some(&path));
        let mut midi = input.midi_router();
        midi.handle(&[0x90, 60, 100]);
        let mut out = [0.0; 256];
        process(&mut engine, &mut out);
        let first = out;
        assert!(first.iter().any(|sample| sample.abs() > 0.01));

        // Replace the bytes without changing the reference, faster than any fade.
        for name in (0..8)
            .flat_map(|_| ["tone-stereo.flac", "tone-mono.wav"])
            .chain(["tone-stereo.ogg"])
        {
            std::fs::copy(fixture(name), path.with_file_name("sample.wav")).unwrap();
            input.update(doc.project());
        }
        midi.handle(&[0x80, 60, 0]);
        for _ in 0..8 {
            process(&mut engine, &mut out);
            input.reclaim();
        }
        assert!(out.iter().all(|sample| sample.abs() < 1e-9));
        midi.handle(&[0x90, 60, 100]);
        process(&mut engine, &mut out);
        let (mut latest, mut latest_input) =
            LiveEngine::new_with_audio(doc.project(), 48_000, Arc::default(), Some(&path));
        let mut latest_midi = latest_input.midi_router();
        latest_midi.handle(&[0x90, 60, 100]);
        let mut expected = [0.0; 256];
        process(&mut latest, &mut expected);
        assert_eq!(out.map(f32::to_bits), expected.map(f32::to_bits));
        assert!(out.iter().any(|sample| sample.abs() > 0.01));
        assert!(
            out.iter()
                .zip(first)
                .any(|(after, before)| (*after - before).abs() > 0.001)
        );
    }
}

#[test]
fn full_kit_replacement_burst_has_bounded_callback_work() {
    let mut doc = Document::new(Project::new("full kit"));
    edit(&mut doc, "patch new", &["direct"]);
    edit(&mut doc, "cable add", &["direct", "note.vel", "out.in"]);
    edit(&mut doc, "kit new", &["beats"]);
    for key in 36..44 {
        edit(
            &mut doc,
            "kit pad set",
            &["beats", &key.to_string(), "direct"],
        );
    }
    edit(&mut doc, "track add", &["kit", "--patch", "beats"]);
    edit(&mut doc, "track volume", &["t1", "-36"]);
    for key in 36..44 {
        for velocity in 40..56 {
            edit(
                &mut doc,
                "note add",
                &[
                    "t1",
                    &key.to_string(),
                    "0",
                    "4",
                    "--vel",
                    &velocity.to_string(),
                ],
            );
        }
    }
    let (mut engine, mut input) = engine::new(doc.project(), 48_000);
    let mut midi = input.midi_router();
    let mut out = [0.0; 1024];
    input.transport(TransportCommand::Play);
    process(&mut engine, &mut out);
    midi.handle(&[0x90, 36, 100]);
    process(&mut engine, &mut out);
    assert!(out[400] > 0.05);

    // No callback runs while the session replaces the same eight graphs repeatedly.
    for index in 0..256 {
        let pitch = ["C4", "D4"][index % 2];
        edit(
            &mut doc,
            "kit pad set",
            &["beats", "36", "direct", "--pitch", pitch],
        );
        input.update(doc.project());
    }
    edit(&mut doc, "kit pad remove", &["beats", "36"]);
    input.update(doc.project());
    midi.handle(&[0x90, 36, 0]);
    input.transport(TransportCommand::Stop);
    for _ in 0..4 {
        process(&mut engine, &mut out);
        input.reclaim();
    }
    assert!(
        !input.status().playing,
        "waiting edits must not delay stop by hundreds of fades"
    );
    assert!(out.iter().all(|sample| sample.abs() < 1e-9));
    midi.handle(&[0x90, 36, 100]);
    process(&mut engine, &mut out);
    assert!(
        out.iter().all(|sample| sample.abs() < 1e-9),
        "the last map removed pad 36"
    );
    midi.handle(&[0x90, 37, 100]);
    process(&mut engine, &mut out);
    assert!(out.iter().any(|sample| *sample > 0.001));
}

#[test]
fn callback_neither_allocates_nor_frees_with_clip_loop_edits_and_song_wraps() {
    let mut document = Document::new(Project::new("realtime clip loops"));
    edit(&mut document, "track add", &["lead"]);
    edit(&mut document, "track add", &["bass"]);
    edit(&mut document, "clip add", &["t1", "0", "2"]);
    edit(&mut document, "clip loop", &["c1", "3"]);
    edit(&mut document, "note add", &["t1", "C4", "0", "2"]);
    edit(&mut document, "loop set", &["0", "4"]);
    edit(&mut document, "loop on", &[]);
    let (mut engine, mut input) = engine::new(document.project(), 48_000);
    input.transport(TransportCommand::Play);
    let mut out = [0.0; 128];
    // Each cycle takes 1,500 blocks; this offset puts wraps inside a block.
    process(&mut engine, &mut out[..64]);
    let mut wraps = 0;
    let mut previous = input.status().position;
    for i in 0..4_600 {
        let change = match i {
            900 => Some(("clip loop", &["c1", "4"][..])),
            1_600 => Some(("clip move", &["c1", "0.25"][..])),
            2_400 => Some(("note add", &["t1", "E4", "3", "0.5"][..])),
            3_200 => Some(("track pan", &["t1", "-0.3"][..])),
            3_400 => Some(("track solo", &["t2"][..])),
            3_600 => Some(("master volume", &["-12"][..])),
            3_700 => Some(("master limiter", &["off"][..])),
            3_800 => Some(("master limiter", &["on"][..])),
            _ => None,
        };
        if let Some((name, args)) = change {
            edit(&mut document, name, args);
            input.update(document.project());
        }
        process(&mut engine, &mut out);
        input.reclaim();
        let position = input.status().position;
        wraps += usize::from(position < previous);
        previous = position;
    }
    assert_eq!(wraps, 3);
}

#[test]
fn callback_neither_allocates_nor_frees_with_cutoff_lanes() {
    let mut doc = Document::new(Project::new("realtime cutoff sweep"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "note add", &["t1", "C3", "0", "1"]);
    edit(&mut doc, "loop set", &["0", "2"]);
    edit(&mut doc, "loop on", &[]);
    edit(
        &mut doc,
        "automation set",
        &["t1", "filter1.cutoff", "0", "200"],
    );
    edit(
        &mut doc,
        "automation set",
        &["t1", "filter1.cutoff", "2", "8000"],
    );
    let (mut engine, mut input) = engine::new(doc.project(), 48_000);
    let pool = AudioPool::default();
    input.transport(TransportCommand::Play);
    let mut out = [0.0; 128];
    for block in 0..750 {
        if block == 375 {
            // The seek should wrap within the same 64-frame callback.
            input.transport(TransportCommand::Seek(Ticks::try_from(1.999).unwrap()));
        }
        let before = doc.project().clone();
        let hz = if block % 2 == 0 { "300" } else { "200" };
        edit(
            &mut doc,
            "automation set",
            &["t1", "filter1.cutoff", "0", hz],
        );
        let changes = live_changes(&before, doc.project(), 48_000, (&pool, &pool));
        assert_eq!(changes.len(), 1, "one prepared change per cutoff edit");
        assert_eq!(changes[0].notes_track(), None);
        input.update(doc.project());
        process(&mut engine, &mut out);
        input.reclaim();
        if block == 375 {
            assert!(input.status().position < 0.01);
        }
    }
}

#[test]
fn callback_neither_allocates_nor_frees_with_lane_edits() {
    let mut doc = Document::new(Project::new("realtime automation"));
    edit(&mut doc, "track add", &["lead"]);
    edit(&mut doc, "note add", &["t1", "C4", "0", "1"]);
    edit(&mut doc, "loop set", &["0", "2"]);
    edit(&mut doc, "loop on", &[]);
    let (mut engine, mut input) = engine::new(doc.project(), 48_000);
    let pool = AudioPool::default();
    input.transport(TransportCommand::Play);
    let mut out = [0.0; 128];
    let mut wraps = 0;
    let mut previous = 0.0;
    for i in 0..750 {
        if i == 375 {
            input.transport(TransportCommand::Seek(Ticks::try_from(1.999).unwrap()));
        }
        let before = doc.project().clone();
        match i % 3 {
            0 => edit(&mut doc, "automation set", &["t1", "volume", "0", "-12"]),
            1 => edit(&mut doc, "automation set", &["t1", "volume", "0", "-20"]),
            _ => edit(&mut doc, "automation clear", &["t1", "volume"]),
        }
        let changes = live_changes(&before, doc.project(), 48_000, (&pool, &pool));
        assert_eq!(changes.len(), 1, "one change per lane edit");
        assert_eq!(changes[0].notes_track(), None);
        input.update(doc.project());
        process(&mut engine, &mut out);
        input.reclaim();
        let position = input.status().position;
        // The seek lands just before the loop end and wraps within that block.
        wraps += usize::from(position < previous);
        previous = position;
    }
    assert_eq!(wraps, 1);
}

#[test]
fn callback_neither_allocates_nor_frees_with_return_edits() {
    let mut document = Document::new(Project::new("realtime returns"));
    edit(&mut document, "track add", &["lead"]);
    edit(&mut document, "note add", &["t1", "C4", "0", "8"]);
    let meters = Arc::new(ff_dsp::MeterBank::default());
    let (mut engine, mut input) = LiveEngine::new(document.project(), 48_000, Arc::clone(&meters));
    let (mut dry, mut dry_input) = engine::new(document.project(), 48_000);
    input.transport(TransportCommand::Play);
    dry_input.transport(TransportCommand::Play);
    let mut out = [0.0; 128];
    let mut reference = [0.0; 128];
    let edits = [
        ("return add", &["room", "--effect", "reverb"][..]),
        ("send set", &["t1", "r1", "-12"]),
        ("send set", &["t1", "r1", "0"]),
        ("automation set", &["t1", "send.r1", "0", "-6"]),
        ("automation set", &["t1", "send.r1", "8", "0"]),
        ("automation enable", &["t1", "send.r1", "off"]),
        ("automation enable", &["t1", "send.r1", "on"]),
        ("return effect set", &["r1", "reverb1.size", "0.9"]),
        ("return volume", &["r1", "-3"]),
        ("return mute", &["r1", "on"]),
        ("return mute", &["r1", "off"]),
        ("return effect add", &["r1", "drive"]),
        ("send remove", &["t1", "r1"]),
        ("send set", &["t1", "r1", "0"]),
        ("return remove", &["r1"]),
    ];
    for (index, (command, args)) in edits.into_iter().enumerate() {
        edit(&mut document, command, args);
        input.update(document.project());
        for _ in 0..if index == 1 { 4 } else { 64 } {
            process(&mut engine, &mut out);
            dry.process(&mut reference);
            input.reclaim();
        }
        let reading = meters.read();
        assert_eq!(reading.strips[0].id, "t1");
        if command == "return remove" {
            assert_eq!(reading.strips.len(), 1);
        } else {
            assert_eq!(reading.strips.len(), 2);
            assert_eq!(reading.strips[1].id, "r1");
        }
        if index == 2 {
            assert_ne!(
                out, reference,
                "the counted callbacks must process a wet signal"
            );
        }
    }
    assert_eq!(out, reference, "removal must leave only the dry signal");
}

#[test]
fn callback_neither_allocates_nor_frees_with_track_insert_edits() {
    let mut doc = Document::new(Project::new("realtime inserts"));
    for (name, args) in [
        ("master limiter", &["off"][..]),
        ("track add", &["remove me"]),
        ("track add", &["bass"]),
        ("track add", &["kick"]),
        ("patch new", &["constant"]),
        ("cable add", &["constant", "note.vel", "out.in"]),
        ("track patch", &["t2", "constant"]),
        ("track patch", &["t3", "constant"]),
        ("note add", &["t2", "C4", "0", "16", "--vel", "127"]),
        ("note add", &["t3", "C4", "0", "16", "--vel", "127"]),
        ("track mute", &["t3", "on"]),
    ] {
        edit(&mut doc, name, args);
    }
    let (mut engine, mut input) = engine::new(doc.project(), 48_000);
    input.transport(TransportCommand::Play);
    let mut out = [0.0; 1024];
    process(&mut engine, &mut out);
    let dry = out[1023];
    assert!(dry > 0.1);

    for (name, args, ducking) in [
        ("track insert add", &["t2", "compressor"][..], true),
        (
            "track insert compressor",
            &["t2", "i1", "--detector", "t3", "--threshold-db", "-36"],
            true,
        ),
        ("track remove", &["t1"], true),
        ("track insert add", &["t1", "eq"], true),
        ("track insert move", &["t1", "i1", "2"], true),
        ("track insert bypass", &["t1", "i1", "on"], false),
        ("track insert bypass", &["t1", "i1", "off"], true),
        ("track insert remove", &["t1", "i1"], false),
    ] {
        edit(&mut doc, name, args);
        input.update(doc.project());
        for _ in 0..64 {
            process(&mut engine, &mut out);
            input.reclaim();
        }
        if ducking {
            let limit = if name == "track insert add" && args[1] == "compressor" {
                0.75
            } else {
                0.5
            };
            assert!(out[1023] < dry * limit, "{name}: expected ducking");
        } else {
            assert_eq!(out[1023].to_bits(), dry.to_bits(), "{name}");
        }
    }

    check_eq_insert_edits(&mut doc, &mut engine, &mut input, dry);
}

fn check_eq_insert_edits(
    doc: &mut Document,
    engine: &mut LiveEngine,
    input: &mut EngineInput,
    dry: f32,
) {
    let mut out = [0.0; 1024];
    for (name, args, settled_gain) in [
        (
            "track insert eq",
            &["t1", "i2", "1", "--gain-db", "-12"][..],
            None,
        ),
        ("track add", &["silent"], None),
        (
            "track insert eq",
            &["t1", "i2", "1", "--gain-db", "6"],
            None,
        ),
        (
            "track insert eq",
            &["t1", "i2", "1", "--gain-db", "-18"],
            Some(-18.0_f32),
        ),
        (
            "automation set",
            &["t1", "i2.band1.gain", "0", "-6"],
            Some(-6.0),
        ),
        (
            "automation set",
            &["t1", "i2.band1.gain", "0", "-9"],
            Some(-9.0),
        ),
        (
            "track insert eq",
            &["t1", "i2", "1", "--gain-db", "-12"],
            Some(-9.0),
        ),
        (
            "automation enable",
            &["t1", "i2.band1.gain", "off"],
            Some(-12.0),
        ),
        (
            "automation enable",
            &["t1", "i2.band1.gain", "on"],
            Some(-9.0),
        ),
        ("track insert bypass", &["t1", "i2", "on"], Some(0.0)),
        ("track insert bypass", &["t1", "i2", "off"], Some(-9.0)),
        (
            "track insert eq",
            &["t1", "i2", "1", "--shape", "high_pass"],
            Some(f32::NEG_INFINITY),
        ),
        (
            "track insert eq",
            &["t1", "i2", "1", "--shape", "low_shelf"],
            Some(-9.0),
        ),
        ("track insert remove", &["t1", "i2"], Some(0.0)),
    ] {
        edit(doc, name, args);
        let prepared = measure(|| input.update(doc.project()));
        assert!(
            prepared.bytes_total < 1 << 20,
            "{name}: duplicated EQ history"
        );
        let blocks = if settled_gain.is_some() { 16 } else { 1 };
        for _ in 0..blocks {
            process(engine, &mut out);
            input.reclaim();
        }
        if let Some(gain) = settled_gain {
            let expected = dry * 10.0_f32.powf(gain / 20.0);
            assert!(
                (out[1023] - expected).abs() < 0.001,
                "{name}: expected {gain} dB"
            );
        }
    }
}

#[test]
fn callback_neither_allocates_nor_frees_with_live_clap_insert_edits() {
    if !plugin::in_fixture("callback_neither_allocates_nor_frees_with_live_clap_insert_edits") {
        return;
    }
    let mut doc = Document::new(Project::new("realtime CLAP insert"));
    for (name, args) in [
        ("master limiter", &["off"][..]),
        ("patch new", &["gate"]),
        ("cable add", &["gate", "note.vel", "out.in"]),
        ("track add", &["keys", "--patch", "gate"]),
        ("note add", &["t1", "C4", "0", "0.01", "--vel", "127"]),
        ("track insert add", &["t1", "clap", "--plugin", "ff.effect"]),
        ("track insert add", &["t1", "eq"]),
    ] {
        edit(&mut doc, name, args);
    }
    let set = |doc: &mut Document, beat, value| {
        let cmd = Command::parse_text("automation set", &["t1", "i1.param:Feedback", beat, value])
            .expect("valid insert lane edit");
        ff_engine::execute_edit(doc, cmd, None).expect("prepare insert lane");
    };
    set(&mut doc, "0", "0");
    set(&mut doc, "1", "0.5");
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    let state = input.effect_state_handle("i1").unwrap().clone();
    let feedback = || {
        state
            .params()
            .unwrap()
            .into_iter()
            .find(|param| param.id == 1)
            .unwrap()
            .value
    };
    input.transport(TransportCommand::Play);
    let mut out = [[0.0; 2]; 512];
    process(&mut live, out.as_flattened_mut());
    assert!(feedback() > 0.0 && feedback() < 0.5);
    assert_eq!(
        out[100][0].to_bits(),
        0,
        "the counted callback processes a wet signal"
    );
    assert!(out[150][0] > 0.1);

    set(&mut doc, "1", "0.75");
    input.update(doc.project());
    input.transport(TransportCommand::Seek(Ticks::try_from(1.0).unwrap()));
    process(&mut live, out.as_flattened_mut());
    assert_eq!(feedback().to_bits(), 0.75_f64.to_bits());
    input.reclaim();
    input.transport(TransportCommand::Stop);
    process(&mut live, out.as_flattened_mut());
    assert!(!input.status().playing);
    for (name, args) in [
        ("track insert bypass", &["t1", "i1", "on"][..]),
        ("track insert move", &["t1", "i1", "2"]),
        ("track insert bypass", &["t1", "i1", "off"]),
        ("track insert remove", &["t1", "i1"]),
    ] {
        edit(&mut doc, name, args);
        input.update(doc.project());
        process(&mut live, out.as_flattened_mut());
        input.reclaim();
    }
}

#[test]
fn callback_neither_allocates_nor_frees_with_live_clap_return_edits() {
    if !plugin::in_fixture("callback_neither_allocates_nor_frees_with_live_clap_return_edits") {
        return;
    }
    let mut doc = Document::new(Project::new("realtime CLAP return"));
    for (name, args) in [
        ("master limiter", &["off"][..]),
        ("patch new", &["gate"]),
        ("cable add", &["gate", "note.vel", "out.in"]),
        ("track add", &["keys", "--patch", "gate"]),
        ("note add", &["t1", "C4", "0", "0.01", "--vel", "127"]),
        ("return add", &[]),
        ("send set", &["t1", "r1", "0"]),
        (
            "return effect add",
            &["r1", "clap", "--plugin", "ff.effect"],
        ),
        ("return effect add", &["r1", "delay"]),
        ("return effect bypass", &["r1", "delay1", "on"]),
    ] {
        edit(&mut doc, name, args);
    }
    let (mut live, mut input) = engine::new(doc.project(), 48_000);
    input.transport(TransportCommand::Play);
    let mut out = [[0.0; 2]; 512];
    process(&mut live, out.as_flattened_mut());
    assert!(input.effect_state_handle("i1").is_some());
    assert!(
        out[150][0] > out[100][0],
        "the return adds the delayed dry signal"
    );
    input.transport(TransportCommand::Stop);
    process(&mut live, out.as_flattened_mut());
    assert!(!input.status().playing);
    for (name, args) in [
        ("return effect bypass", &["r1", "i1", "on"][..]),
        ("return effect move", &["r1", "i1", "2"]),
        ("return effect bypass", &["r1", "i1", "off"]),
        ("return effect remove", &["r1", "i1"]),
    ] {
        edit(&mut doc, name, args);
        input.update(doc.project());
        process(&mut live, out.as_flattened_mut());
        input.reclaim();
    }
}

#[test]
fn callback_neither_allocates_nor_frees_when_audio_seeks_wraps_and_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.ffp");
    std::fs::write(
        dir.path().join("tone.flac"),
        include_bytes!("fixtures/tone-stereo.flac"),
    )
    .unwrap();
    let mut document = Document::new(Project::new("realtime audio"));
    document
        .execute(Command::AudioImport {
            file: "tone.flac".into(),
            seconds: Some(0.5),
            source_stem: Some("tone".into()),
            track: None,
            start: None,
            length: Some("1".parse().unwrap()),
        })
        .unwrap();
    edit(&mut document, "clip loop", &["c1", "3"]);
    edit(&mut document, "loop set", &["0", "2"]);
    edit(&mut document, "loop on", &[]);
    let meters = Arc::new(ff_dsp::MeterBank::default());
    let (mut engine, mut input) =
        LiveEngine::new_with_audio(document.project(), 48_000, Arc::clone(&meters), Some(&path));
    let mut out = [0.0; 512];
    input.transport(TransportCommand::Play);
    process(&mut engine, &mut out);
    assert!(out.iter().any(|sample| sample.abs() > 0.1));
    let reading = meters.read();
    assert_eq!(reading.strips[0].id, "t1");
    assert!(reading.strips[0].left > 0.1);
    assert!(reading.master.left > 0.1);
    input.transport(TransportCommand::Seek("1.997".parse().unwrap()));
    process(&mut engine, &mut out);
    assert!(
        input.status().position < 0.01,
        "wrapped during the callback"
    );
    assert!(out.iter().any(|sample| sample.abs() > 0.1));
    edit(&mut document, "clip move", &["c1", "1"]);
    input.update(document.project());
    process(&mut engine, &mut out);
    assert!(out[128..].iter().all(|sample| sample.abs() < f32::EPSILON));
    input.reclaim();
}

#[test]
fn callback_neither_allocates_nor_frees_with_audition_traffic() {
    let mut document = Document::new(Project::new("realtime auditions"));
    edit(&mut document, "track add", &["one"]);
    edit(&mut document, "track add", &["two"]);
    edit(&mut document, "kit new", &["beats"]);
    edit(&mut document, "kit pad set", &["beats", "7", "pad"]);
    edit(&mut document, "kit pad set", &["beats", "127", "lead"]);
    let (mut engine, mut input) = engine::new(document.project(), 48_000);
    let audition = |input: &mut EngineInput, patch, beats| {
        input
            .audition(
                patch,
                None,
                None,
                Some(Ticks::try_from(beats).expect("valid length")),
                None,
            )
            .expect("factory patch exists");
    };
    let mut out = [0.0; 960];
    audition(&mut input, "sub-bass", 0.125);
    for _ in 0..100 {
        process(&mut engine, &mut out);
        input.reclaim();
    }
    assert!(out.iter().all(|sample| sample.abs() < f32::EPSILON));

    input.audition_kit("beats", None).unwrap();
    for _ in 0..51 {
        process(&mut engine, &mut out);
        input.reclaim();
    }
    input.audition_kit("beats", None).unwrap();
    process(&mut engine, &mut out);
    input.reclaim();
    process(&mut engine, &mut out);
    input.reclaim();
    audition(&mut input, "lead", 0.125);
    process(&mut engine, &mut out[..2]);
    input.reclaim();

    // Fill the return ring while the fade is still running. The old audition
    // and the one that finishes during these blocks must both survive here.
    for i in 0..128 {
        assert!(input.arm(if i % 2 == 0 { "t2" } else { "t1" }));
    }
    for _ in 0..100 {
        process(&mut engine, &mut out);
    }
    assert!(out.iter().all(|sample| sample.abs() < f32::EPSILON));
    input.reclaim();

    input.audition_kit("beats", None).unwrap();
    process(&mut engine, &mut out);
    input.transport(TransportCommand::Stop);
    for block in 0..200 {
        process(&mut engine, &mut out);
        input.reclaim();
        assert!(input.status().position.abs() < f64::EPSILON);
        if block >= 150 {
            assert!(out.iter().all(|sample| sample.abs() < f32::EPSILON));
        }
    }

    audition(&mut input, "keys", 1.0);
    process(&mut engine, &mut out);
    input.reclaim();
    assert!(out.iter().any(|sample| sample.abs() > 0.01));
    input.reset(&Project::new("replacement"));
    process(&mut engine, &mut out);
    input.reclaim();
    assert!(out.iter().all(|sample| sample.abs() < f32::EPSILON));
}

#[test]
fn callback_neither_allocates_nor_frees_with_stage_meters_and_watched_eq_tap() {
    let mut document = Document::new(Project::new("realtime telemetry"));
    edit(&mut document, "track add", &["lead"]);
    edit(&mut document, "note add", &["t1", "C4", "0", "4"]);
    edit(&mut document, "track insert add", &["t1", "eq"]);
    edit(&mut document, "track insert add", &["t1", "compressor"]);
    edit(&mut document, "return add", &["bus"]);
    edit(&mut document, "return effect add", &["r1", "compressor"]);
    edit(&mut document, "send set", &["t1", "r1", "-3"]);
    edit(&mut document, "master effect add", &["eq"]);
    edit(&mut document, "master effect add", &["compressor"]);

    let meters = Arc::new(ff_dsp::MeterBank::default());
    let tap = Arc::new(ff_dsp::EqSpectrumTap::default());
    let (engine, mut input) = LiveEngine::new(document.project(), 48_000, Arc::clone(&meters));
    let mut engine = engine.with_eq_tap(Arc::clone(&tap));
    input.transport(TransportCommand::Play);
    let mut out = [0.0; 512];

    // Idle tap: zero allocations on the audio callback.
    process(&mut engine, &mut out);

    // Active watched EQ tap: zero allocations on target switch, ring wrap, and clear.
    assert!(tap.watch("t1", "i1"));
    for _ in 0..24 {
        process(&mut engine, &mut out);
    }
    assert!(tap.read_spectrum().is_some_and(|reading| !reading.silent));
    tap.clear();
    process(&mut engine, &mut out);
    assert!(tap.read_spectrum().is_none());
}
