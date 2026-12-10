//! Gesture edits and Komplete Kontrol tap tempo without physical devices.
#![forbid(unsafe_code)]

use ff_core::{Command, GestureId};
use ff_engine::{Request, Session, SessionHandle, audio::AudioOptions};

fn silent_session() -> SessionHandle {
    Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        true,
    )
    .expect("the silent clock starts")
}

#[test]
fn gesture_requests_refuse_non_edits_without_side_effects() {
    let session = silent_session();
    let before = session.status();
    for request in [
        Command::Play.into(),
        Command::Status.into(),
        Request::Batch(vec![
            (1, Command::TempoSet { bpm: 90.0 }),
            (2, Command::Play),
        ]),
    ] {
        let reply = session.execute_gesture(request, GestureId(1));
        assert_eq!(reply.result.unwrap_err().code, "gesture_edit_only");
        assert_eq!(reply.revision, before.revision);
        assert_eq!(session.status(), before);
    }
}

#[test]
fn a_gesture_can_start_with_a_batch_and_keeps_publishing_edits() {
    let session = silent_session();
    let before = session.snapshot();
    let status = session.status();
    let gesture = GestureId(1);
    let batch = Request::Batch(vec![(1, Command::TempoSet { bpm: 90.0 })]);
    let first = session.execute_gesture(batch, gesture);
    first.result.unwrap();
    assert_eq!(first.revision, status.revision + 1);
    assert_eq!(session.snapshot().tempo().to_bits(), 90.0_f64.to_bits());
    let second = session.execute_gesture(Command::TempoSet { bpm: 110.0 }.into(), gesture);
    second.result.unwrap();
    assert_eq!(second.revision, status.revision + 2);
    assert_eq!(session.snapshot().tempo().to_bits(), 110.0_f64.to_bits());
    assert_eq!(session.status().undo_depth, status.undo_depth + 1);
    session.execute(Command::Undo.into()).result.unwrap();
    assert_eq!(session.snapshot(), before);
}
