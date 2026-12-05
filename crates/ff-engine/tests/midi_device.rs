//! End-to-end ALSA sequencer check; no physical keyboard is needed.
#![cfg(target_os = "linux")]
#![forbid(unsafe_code)]

use std::{
    thread,
    time::{Duration, Instant},
};

use ff_core::Command;
use ff_engine::{Session, SessionHandle, audio::AudioOptions};
use midir::{MidiOutput, MidiOutputConnection, ext::VirtualOutput};
use serde_json::Value;

fn output(name: &str) -> MidiOutputConnection {
    MidiOutput::new(name)
        .expect("the ALSA sequencer is available")
        .create_virtual(name)
        .expect("the sequencer can open a virtual output")
}

fn execute(session: &SessionHandle, name: &str, args: &[&str]) -> Value {
    session
        .execute(
            Command::parse_text(name, args)
                .expect("valid test command")
                .into(),
        )
        .result
        .expect("session command succeeds")
}

fn ports(session: &SessionHandle) -> Value {
    execute(session, "midi list", &[])
}

fn connected(ports: &Value, name: &str) -> Option<bool> {
    ports
        .as_array()?
        .iter()
        .find(|port| port["name"].as_str().is_some_and(|s| s.contains(name)))?["connected"]
        .as_bool()
}

fn wait_until(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "timed out waiting for the sequencer or playback clock"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
#[ignore = "requires the ALSA sequencer"]
fn virtual_ports_connect_send_notes_and_release_a_held_key_on_removal() {
    let first = output("ff test keyboard A");
    let session = Session::start_with_options(
        None,
        AudioOptions {
            no_audio: true,
            ..AudioOptions::default()
        },
        false,
    )
    .unwrap();
    let initial = ports(&session);
    assert_eq!(connected(&initial, "ff test keyboard A"), Some(true));
    assert_ne!(connected(&initial, "Midi Through"), Some(true));
    let mut second = output("ff test keyboard B");
    assert_eq!(
        connected(&ports(&session), "ff test keyboard B"),
        Some(false)
    );
    for fragment in ["ff test keyboard", "no such ff test keyboard"] {
        let error = session
            .execute(
                Command::MidiConnect {
                    port: fragment.into(),
                }
                .into(),
            )
            .result
            .unwrap_err();
        assert_eq!(error.code, "midi_port_match");
        assert!(
            error.message.contains("ff test keyboard A")
                && error.message.contains("ff test keyboard B")
        );
    }
    execute(&session, "midi connect", &["KEYBOARD B"]);
    let third = output("ff test keyboard C");
    execute(&session, "midi rescan", &[]);
    assert_eq!(
        connected(&ports(&session), "ff test keyboard C"),
        Some(true)
    );

    execute(&session, "track add", &["keys"]);
    execute(&session, "record", &[]);
    second.send(&[0x90, 60, 90]).unwrap();
    wait_until(|| session.status().transport.position > 0.15);
    drop(second);
    // Do not rescan: the session should discover the removal itself.
    wait_until(|| {
        session.status().midi.is_some_and(|midi| {
            midi.ports
                .iter()
                .all(|port| !port.name.contains("ff test keyboard B"))
        })
    });
    let removed_at = session.status().transport.position;
    wait_until(|| session.status().transport.position > removed_at + 0.15);
    execute(&session, "stop", &[]);
    let project = session.snapshot();
    let notes = project.tracks()[0].notes();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].pitch().midi(), 60);
    assert_eq!(notes[0].vel(), 90);
    let end = notes[0].start().beats() + notes[0].length().beats();
    assert!(end < session.status().transport.position - 0.08);
    execute(&session, "quit", &["--force"]);
    drop((first, third));
}
