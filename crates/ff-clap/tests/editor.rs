//! Drive the CLAP owner without an X server or a synthetic XID.
#![forbid(unsafe_code)]

use std::{env, fs, process, sync::mpsc::Receiver, time::Duration};

use ff_clap::{
    EditorError, fixture_instances, prepare_instrument, prepare_live_effect,
    prepare_live_instrument,
    test_editor::{Call, Input, recording_window, request},
};

fn in_fixture(test: &str) -> bool {
    const ROOT: &str = "FF_TEST_CLAP_SYSTEM_ROOT";
    if env::var_os(ROOT).is_some() {
        return true;
    }
    let plugins = tempfile::tempdir().expect("temporary catalog");
    fs::write(plugins.path().join("fixture-gui.clap"), b"").expect("fixture entry");
    let child = process::Command::new(env::current_exe().expect("test executable"))
        .args(["--exact", test])
        .env(ROOT, plugins.path())
        .env_remove("DISPLAY")
        .output()
        .expect("isolated owner process");
    assert!(
        child.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    false
}

fn observed(calls: &Receiver<Call>, expected: &[Call]) {
    for call in expected {
        assert_eq!(
            &calls
                .recv_timeout(Duration::from_secs(2))
                .expect("owner call"),
            call
        );
    }
}

#[test]
fn editor_belongs_to_the_live_generation() {
    if !in_fixture("editor_belongs_to_the_live_generation") {
        return;
    }
    let (window, calls) = recording_window(None);
    let synth = prepare_live_instrument("ff.fixture.gui", 48_000, 0, None).unwrap();
    let handle = synth.state_handle();
    let opened = [
        Call::Window,
        Call::Create,
        Call::SizeHints((320, 200), (320, 200), true),
        Call::Resize(320, 200),
        Call::Parent,
        Call::Map,
        Call::Show,
    ];
    let closed = [Call::Hide, Call::Destroy, Call::Release];
    handle.show_editor().unwrap();
    observed(&calls, &opened);
    handle.show_editor().unwrap();
    observed(&calls, &[Call::Raise]);
    window.send(Input::Resize(341, 225)).unwrap();
    observed(
        &calls,
        &[
            Call::SetSize(340, 225),
            Call::SizeHints((340, 225), (320, 200), true),
            Call::Resize(340, 225),
        ],
    );

    for (input, expected) in [
        (Input::Hide, &[Call::Hide, Call::Unmap][..]),
        (Input::Show, &[Call::Map, Call::Show]),
        (
            Input::Resize(359, 226),
            &[
                Call::SizeHints((359, 226), (320, 200), true),
                Call::Resize(359, 226),
            ],
        ),
        (Input::Closed(true), &[Call::Destroy, Call::Release]),
    ] {
        request(input);
        handle.snapshot().unwrap();
        observed(&calls, expected);
    }
    for destroyed in [Some(false), None] {
        handle.show_editor().unwrap();
        observed(&calls, &opened);
        if let Some(destroyed) = destroyed {
            request(Input::Closed(destroyed));
            handle.snapshot().unwrap();
        } else {
            window.send(Input::Close).unwrap();
        }
        observed(&calls, &closed);
    }
    assert_eq!(
        fixture_instances(),
        (1, 0),
        "editor does not replace or retire the synth"
    );
    handle.show_editor().unwrap();
    observed(&calls, &opened);
    drop(synth);
    observed(&calls, &closed);
    assert_eq!(fixture_instances(), (1, 1));
    assert!(matches!(
        handle.show_editor(),
        Err(EditorError::NoLiveInstance)
    ));
}

#[test]
fn effect_editor_closes_on_retirement() {
    if !in_fixture("effect_editor_closes_on_retirement") {
        return;
    }
    let (_window, calls) = recording_window(None);
    let effect = prepare_live_effect("ff.effect.gui", 48_000, None).unwrap();
    let handle = effect.state_handle();
    handle.show_editor().unwrap();
    observed(
        &calls,
        &[
            Call::Window,
            Call::Create,
            Call::SizeHints((320, 200), (320, 200), true),
            Call::Resize(320, 200),
            Call::Parent,
            Call::Map,
            Call::Show,
        ],
    );
    drop(effect);
    observed(&calls, &[Call::Hide, Call::Destroy, Call::Release]);
}

#[test]
fn partial_failures_unwind_and_allow_reopen() {
    if !in_fixture("partial_failures_unwind_and_allow_reopen") {
        return;
    }
    let synth = prepare_live_instrument("ff.fixture.gui", 48_000, 0, None).unwrap();
    let state = synth.state_handle();
    for (failure, expected) in [
        (
            Call::Create,
            &[Call::Window, Call::Create, Call::Release][..],
        ),
        (
            Call::Parent,
            &[
                Call::Window,
                Call::Create,
                Call::SizeHints((320, 200), (320, 200), true),
                Call::Resize(320, 200),
                Call::Parent,
                Call::Destroy,
                Call::Release,
            ],
        ),
        (
            Call::Show,
            &[
                Call::Window,
                Call::Create,
                Call::SizeHints((320, 200), (320, 200), true),
                Call::Resize(320, 200),
                Call::Parent,
                Call::Map,
                Call::Show,
                Call::Hide,
                Call::Destroy,
                Call::Release,
            ],
        ),
    ] {
        let (_window, calls) = recording_window(Some(failure));
        assert!(state.show_editor().is_err());
        observed(&calls, expected);
        assert!(calls.try_recv().is_err());
    }
    let (_window, calls) = recording_window(None);
    state.show_editor().unwrap();
    observed(
        &calls,
        &[
            Call::Window,
            Call::Create,
            Call::SizeHints((320, 200), (320, 200), true),
            Call::Resize(320, 200),
            Call::Parent,
            Call::Map,
            Call::Show,
        ],
    );
    drop(synth);
    observed(&calls, &[Call::Hide, Call::Destroy, Call::Release]);
}

#[test]
fn headless_and_unsupported_instruments_never_open_a_window() {
    if !in_fixture("headless_and_unsupported_instruments_never_open_a_window") {
        return;
    }
    let synth = prepare_live_instrument("ff.fixture.gui", 48_000, 0, None).unwrap();
    assert!(matches!(
        synth.state_handle().show_editor(),
        Err(EditorError::Display(_))
    ));
    synth.state_handle().snapshot().unwrap();
    let plain = prepare_live_instrument("ff.fixture", 48_000, 0, None).unwrap();
    assert!(matches!(
        plain.state_handle().show_editor(),
        Err(EditorError::Unsupported)
    ));
    let offline = prepare_instrument("ff.fixture.gui", 48_000).unwrap();
    assert!(matches!(
        offline.state_handle().show_editor(),
        Err(EditorError::NoLiveInstance)
    ));
}
