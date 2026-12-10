//! Read and edit parameters through the installed CLAP owner's public API.
#![forbid(unsafe_code)]

use std::{
    os::unix::net::UnixStream,
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

use ff_clap::{
    BlockTime, ClapError, Edit, FIXTURE_DEACTIVATIONS, HostEvent, LiveEdit, NoteEdge, Param,
    ParamEdge, ParamFlags, ParamLookup, ParamValue, describe_state, edit_state, find_param,
    fixture_instances, fixture_socket, prepare_instrument_with_state, prepare_live_instrument,
};

#[path = "support/fixture.rs"]
mod fixture;

const SYNTH: &str = "ff.fixture";
const READ_ONLY: &str = "ff.fixture.read-only";
const NO_PARAMS: &str = "ff.fixture.no-params";
const LEGACY: &[u8] = &[0, 255, 128, 64];

fn in_fixture(test: &str) -> bool {
    fixture::in_fixture(test, "fixture-params.clap")
}

fn gain() -> Param {
    Param {
        id: 0,
        name: "Gain".into(),
        module: String::new(),
        min: 0.0,
        max: 128.0,
        default: 128.0,
        value: 128.0,
        text: Some("128".into()),
        flags: ParamFlags {
            stepped: true,
            ..ParamFlags::default()
        },
    }
}

fn level() -> Param {
    Param {
        id: 1,
        name: "Level".into(),
        module: "Amp".into(),
        min: 0.0,
        max: 1.0,
        default: 1.0,
        value: 1.0,
        text: Some("1.00".into()),
        flags: ParamFlags {
            automatable: true,
            ..ParamFlags::default()
        },
    }
}

#[test]
fn describes_both_parameters_and_restores_legacy_state() {
    if !in_fixture("describes_both_parameters_and_restores_legacy_state") {
        return;
    }
    assert_eq!(describe_state(SYNTH, None).unwrap(), [gain(), level()]);
    let old_gain = Param {
        value: 64.0,
        text: Some("64".into()),
        ..gain()
    };
    assert_eq!(
        describe_state(SYNTH, Some(LEGACY)).unwrap(),
        [old_gain, level()]
    );
    assert!(matches!(
        describe_state(SYNTH, Some(&LEGACY[..3])),
        Err(ClapError::StateLoad(_))
    ));
    assert_eq!(fixture_instances(), (3, 3));
    assert_eq!(FIXTURE_DEACTIVATIONS.load(Ordering::Relaxed), 0);
}

#[test]
fn edits_plain_and_text_values_and_rounds_gain() {
    if !in_fixture("edits_plain_and_text_values_and_rounds_gain") {
        return;
    }
    for value in [ParamValue::Plain(0.25), ParamValue::Text("0.25".into())] {
        let edited = edit_state(SYNTH, None, Edit::Param { id: 1, value }).unwrap();
        let quiet_level = Param {
            value: 0.25,
            text: Some("0.25".into()),
            ..level()
        };
        assert_eq!(edited.params, Some((quiet_level.clone(), level())));
        assert_eq!(
            describe_state(SYNTH, Some(&edited.bytes)).unwrap(),
            [gain(), quiet_level]
        );
    }
    let edited = edit_state(
        SYNTH,
        Some(LEGACY),
        Edit::Param {
            id: 0,
            value: ParamValue::Plain(3.6),
        },
    )
    .unwrap();
    let (param, _) = edited.params.unwrap();
    assert_eq!(
        param,
        Param {
            value: 4.0,
            text: Some("4".into()),
            ..gain()
        }
    );
    assert_eq!(
        describe_state(SYNTH, Some(&edited.bytes)).unwrap(),
        [param, level()]
    );
    assert_eq!(fixture_instances(), (6, 6));
    assert_eq!(FIXTURE_DEACTIVATIONS.load(Ordering::Relaxed), 0);
}

#[test]
fn rejects_invalid_edits_and_reports_a_missing_extension() {
    if !in_fixture("rejects_invalid_edits_and_reports_a_missing_extension") {
        return;
    }
    let set = |plugin, id, value| edit_state(plugin, None, Edit::Param { id, value });
    for value in [f64::NAN, f64::INFINITY, -0.01, 1.01] {
        let Err(ClapError::ParamRange { min, max }) = set(SYNTH, 1, ParamValue::Plain(value))
        else {
            panic!("expected a range error for {value}");
        };
        assert_eq!((min, max), (0.0, 1.0));
    }
    assert!(matches!(
        set(SYNTH, 0, ParamValue::Plain(128.1)),
        Err(ClapError::ParamRange { .. })
    ));
    assert!(matches!(
        set(SYNTH, 99, ParamValue::Plain(0.0)),
        Err(ClapError::UnknownParam(99))
    ));
    assert!(matches!(
        set(SYNTH, 1, ParamValue::Text("loud".into())),
        Err(ClapError::ParamText)
    ));
    assert!(matches!(
        set(READ_ONLY, 1, ParamValue::Plain(0.25)),
        Err(ClapError::ReadOnly(1))
    ));
    let params = describe_state(READ_ONLY, None).unwrap();
    assert!(params[1].flags.read_only);
    assert_eq!(params[1].text, None);
    assert!(matches!(
        describe_state(NO_PARAMS, None),
        Err(ClapError::NoParams)
    ));
    assert!(matches!(
        set(NO_PARAMS, 1, ParamValue::Plain(0.25)),
        Err(ClapError::NoParams)
    ));
}

#[test]
fn reads_restored_values_and_renders_at_the_edited_level() {
    if !in_fixture("reads_restored_values_and_renders_at_the_edited_level") {
        return;
    }
    let edited = edit_state(
        SYNTH,
        Some(LEGACY),
        Edit::Param {
            id: 1,
            value: ParamValue::Plain(0.25),
        },
    )
    .unwrap();
    let expected = describe_state(SYNTH, Some(&edited.bytes)).unwrap();
    let live =
        prepare_live_instrument(SYNTH, 48_000, 0, Some(edited.bytes.as_slice().into())).unwrap();
    assert_eq!(live.state_handle().params().unwrap(), expected);
    let peak = |bytes, expected: &[Param]| {
        let mut instrument = prepare_instrument_with_state(SYNTH, Some(bytes), 48_000)
            .expect("fixture starts processing offline");
        assert_eq!(
            instrument
                .state_handle()
                .params()
                .expect("read active params"),
            expected
        );
        instrument
            .process(
                0,
                8,
                &[NoteEdge {
                    frame: 2,
                    id: 0,
                    key: 60,
                    velocity: Some(127),
                }],
                &mut [].as_slice(),
                120.0,
            )
            .expect("render test note");
        (0..8)
            .flat_map(|frame| instrument.sample(frame))
            .map(f32::abs)
            .fold(0.0, f32::max)
    };
    let full = peak(LEGACY.into(), &describe_state(SYNTH, Some(LEGACY)).unwrap());
    let quiet = peak(edited.bytes.into(), &expected);
    assert!(full > 0.0);
    assert!((quiet - full * 0.25).abs() < f32::EPSILON);
}

#[test]
fn queued_level_changes_the_next_block_and_the_queue_is_bounded() {
    if !in_fixture("queued_level_changes_the_next_block_and_the_queue_is_bounded") {
        return;
    }
    let mut live = prepare_live_instrument(SYNTH, 48_000, 1, None).unwrap();
    let state = live.state_handle();
    let time = |frame| BlockTime {
        frame,
        beat: 0.0,
        tempo: 120.0,
        playing: false,
    };
    let note = NoteEdge {
        frame: 0,
        id: 0,
        key: 60,
        velocity: Some(127),
    };
    live.process_live(time(0), 0, 8, &[note], &mut [].as_slice(), false)
        .unwrap();
    let full = live.sample(0)[0];
    assert!(full > 0.0);
    for _ in 0..63 {
        assert!(state.queue_param(1, 0.75).unwrap());
    }
    assert!(state.queue_param(1, 0.25).unwrap());
    assert!(matches!(
        state
            .edit_param(Edit::Param {
                id: 1,
                value: ParamValue::Text("0.5".into())
            })
            .unwrap(),
        LiveEdit::Fallback { id: 1, value: 0.5 }
    ));
    assert_eq!(state.params().unwrap()[1].value, 1.0);
    live.process_live(time(8), 0, 8, &[], &mut [].as_slice(), false)
        .unwrap();
    assert_eq!(live.sample(0)[0], full * 0.25);
    assert_eq!(live.sample(7)[0], full * 0.25);
    assert_eq!(state.params().unwrap()[1].value, 0.25);
    assert!(state.queue_param(1, 0.5).unwrap());
}

#[test]
fn owner_flushes_the_pending_edit_while_restarting() {
    if !fixture::in_fixture(
        "owner_flushes_the_pending_edit_while_restarting",
        "fixture-events.clap",
    ) {
        return;
    }
    let (socket, _peer) = UnixStream::pair().unwrap();
    let events = fixture_socket(socket, true);
    let mut live = prepare_live_instrument("ff.fixture.events", 48_000, 0, None).unwrap();
    let state = live.state_handle();
    let block = |frame| BlockTime {
        frame,
        beat: 0.0,
        tempo: 120.0,
        playing: false,
    };
    assert!(
        live.process_live(block(0), 0, 1, &[], &mut [].as_slice(), false)
            .unwrap()
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    while !state.process_requested() {
        assert!(
            Instant::now() < deadline,
            "owner never forwarded the restart request"
        );
        thread::sleep(Duration::from_millis(1));
    }
    thread::scope(|scope| {
        let editing = scope.spawn(|| {
            state.edit_param(Edit::Param {
                id: 1,
                value: ParamValue::Text("0.25".into()),
            })
        });
        loop {
            let event = events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            if matches!(event, HostEvent::ParamText) {
                break;
            }
        }
        // Give the stopped processor back to the owner but do not run another block.
        assert!(
            !live
                .process_live(block(1), 0, 1, &[], &mut [].as_slice(), false)
                .unwrap()
        );
        let LiveEdit::Applied { param, previous } = editing.join().unwrap().unwrap() else {
            panic!("the inactive plugin must flush the edit instead of waiting for audio");
        };
        assert_eq!((previous.value, param.value), (1.0, 0.25));
        assert_eq!(FIXTURE_DEACTIVATIONS.load(Ordering::Relaxed), 1);
    });
}

#[test]
fn automation_merges_at_sample_offsets_and_defers_the_overflow() {
    if !in_fixture("automation_merges_at_sample_offsets_and_defers_the_overflow") {
        return;
    }
    let mut instrument = prepare_instrument_with_state(SYNTH, None, 48_000).unwrap();
    let note = NoteEdge {
        frame: 2,
        id: 0,
        key: 60,
        velocity: Some(127),
    };
    let edge = |frame, value| ParamEdge {
        frame,
        id: 1,
        value,
    };
    let mut edits = vec![edge(2, 0.5), edge(4, 0.25)];
    edits.extend([edge(5, 0.125); 126]);
    edits.extend([edge(6, 0.75); 129]);
    edits.push(edge(7, 1.0));
    let mut pending = edits.as_slice();
    // The fixture rejects a parameter event after a note at the same offset.
    instrument
        .process(0, 8, &[note], &mut pending, 120.0)
        .unwrap();
    let full = 1.0;
    assert_eq!(instrument.sample(1)[0], 0.0);
    assert_eq!(instrument.sample(2)[0], full * 0.5);
    assert_eq!(instrument.sample(3)[0], full * 0.5);
    assert_eq!(instrument.sample(4)[0], full * 0.25);
    assert_eq!(instrument.sample(7)[0], full * 0.125);
    assert_eq!(pending.len(), 130);
    instrument.process(8, 8, &[], &mut pending, 120.0).unwrap();
    assert_eq!(instrument.sample(0)[0], full * 0.75);
    assert_eq!(pending.len(), 2);
    instrument.process(16, 8, &[], &mut pending, 120.0).unwrap();
    assert_eq!(instrument.sample(0)[0], full);
    assert!(pending.is_empty());
}

#[test]
fn a_queued_edit_wins_its_sample_until_the_next_automation_edge() {
    if !in_fixture("a_queued_edit_wins_its_sample_until_the_next_automation_edge") {
        return;
    }
    let mut live = prepare_live_instrument(SYNTH, 48_000, 1, None).unwrap();
    assert!(live.state_handle().queue_param(1, 0.5).unwrap());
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
    let lanes = [
        ParamEdge {
            frame: 0,
            id: 1,
            value: 0.25,
        },
        ParamEdge {
            frame: 4,
            id: 1,
            value: 0.75,
        },
    ];
    live.process_live(time, 0, 8, &[note], &mut lanes.as_slice(), false)
        .unwrap();
    assert_eq!(live.sample(0), [0.5; 2]);
    assert_eq!(live.sample(3), [0.5; 2]);
    assert_eq!(live.sample(4), [0.75; 2]);
}

#[test]
fn finds_ids_and_names_and_reports_ambiguous_paths() {
    let params = [
        gain(),
        level(),
        Param {
            id: 2,
            module: "Filter".into(),
            ..level()
        },
    ];
    for (key, index) in [
        ("01", 1),
        ("gAiN", 0),
        ("AMP/level", 1),
        ("filter/LEVEL", 2),
    ] {
        assert_eq!(find_param(&params, key).unwrap(), &params[index]);
    }
    assert!(matches!(
        find_param(&params, "Level"),
        Err(ParamLookup::NotUnique(paths)) if paths == ["Amp/Level", "Filter/Level"]
    ));
    for key in ["99", "4294967296", "lev", "", "Amp/Gain"] {
        assert!(matches!(
            find_param(&params, key),
            Err(ParamLookup::Unknown)
        ));
    }
}
