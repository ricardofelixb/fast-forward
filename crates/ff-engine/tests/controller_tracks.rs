//! Track controls on a silent session with a synthetic Komplete Kontrol keyboard.
#![forbid(unsafe_code)]

#[path = "support/controller.rs"]
mod controller;

use std::{
    fs,
    os::unix::net::UnixDatagram,
    time::{Duration, Instant},
};

use ff_core::Command;
use ff_engine::{Controller, Session, SessionHandle, audio::AudioOptions};
use ff_kontrol::{Button, Controls, Level, encode, host_mode, midi_mode, models::Model, screen};

use controller::led_report;

const MODEL: Model = Model::M32;
const TIMEOUT: Duration = Duration::from_secs(3);

struct Keyboard {
    _controller: Controller,
    session: SessionHandle,
    peer: UnixDatagram,
    controls: Controls,
}

impl Keyboard {
    fn new() -> Self {
        let session = Session::start_with_options(
            None,
            AudioOptions {
                no_audio: true,
                ..AudioOptions::default()
            },
            true,
        )
        .expect("start the silent clock");
        for args in [&["Bass"][..], &["Drums", "--audio"], &["Keys"], &["Lead"]] {
            session
                .execute(
                    Command::parse_text("track add", args)
                        .expect("track add")
                        .into(),
                )
                .result
                .expect("add a track");
        }
        let (device, peer) = UnixDatagram::pair().expect("connect a fake keyboard");
        peer.set_read_timeout(Some(TIMEOUT))
            .expect("set a report timeout");
        let controller = Controller::start_with_device(session.clone(), MODEL, device);
        let keyboard = Self {
            _controller: controller,
            session,
            peer,
            controls: Controls::default(),
        };
        keyboard.send(); // Establish the decoder baseline.
        keyboard.expect_report(&host_mode());
        keyboard.expect_leds(&[]);
        keyboard.expect_page("Bass");
        keyboard
    }

    fn send(&self) {
        self.peer
            .send(&encode(MODEL, &self.controls))
            .expect("send a control report");
    }

    fn press(&mut self, buttons: &[Button]) {
        for &button in buttons {
            self.controls.set_button(button, true);
        }
        self.send();
        for &button in buttons {
            self.controls.set_button(button, false);
        }
        self.send();
    }

    fn turn_encoder(&mut self, position: u8) {
        self.controls.set_encoder(position);
        self.send();
    }

    fn execute(&self, command: Command) {
        self.session
            .execute(command.into())
            .result
            .expect("execute a session command");
    }

    fn expect_report(&self, expected: &[u8]) {
        let mut data = [0; 1024];
        let length = self.peer.recv(&mut data).expect("receive a HID report");
        assert_eq!(&data[..length], expected);
    }

    fn expect_leds(&self, changes: &[(Button, Level)]) {
        let mut levels = vec![(Button::Undo, Level::Dim)];
        levels.extend_from_slice(changes);
        self.expect_report(&led_report(MODEL, true, &levels));
    }

    fn expect_frame(&self, frame: &screen::Frame) {
        for packet in screen::reports(MODEL, frame) {
            self.expect_report(&packet);
        }
    }

    fn expect_page(&self, title: &str) {
        let patch = (!matches!(title, "Gate" | "Missing")).then(ff_core::init_patch);
        self.expect_frame(&controller::patch_page(title, patch, 1));
    }

    fn expect_armed(&self, id: &str) {
        assert_eq!(self.session.status().armed.as_deref(), Some(id));
    }
}

#[test]
fn encoder_and_headless_pushes_select_note_tracks_in_track_order() {
    let mut keyboard = Keyboard::new();
    let undo_depth = keyboard.session.status().undo_depth;
    keyboard.turn_encoder(2);
    keyboard.expect_page("Lead");
    keyboard.expect_armed("t4");
    keyboard.turn_encoder(4); // Already at the end.
    keyboard.press(&[Button::Left, Button::Right, Button::Press]);
    keyboard.press(&[Button::Up]);
    keyboard.expect_page("Keys");
    keyboard.expect_armed("t3");
    keyboard.press(&[Button::Down]);
    keyboard.expect_page("Lead");
    keyboard.expect_armed("t4");
    keyboard.turn_encoder(0); // Four detents back, stopping at Bass.
    keyboard.expect_page("Bass");
    keyboard.expect_armed("t1");
    assert_eq!(keyboard.session.status().undo_depth, undo_depth);

    keyboard.press(&[Button::Track]);
    keyboard.expect_leds(&[(Button::Track, Level::Bright)]);
    keyboard.expect_frame(&screen::message(&[">   Bass", "    Keys", "    Lead"]));
    keyboard.turn_encoder(1);
    keyboard.expect_frame(&screen::message(&["    Bass", ">   Keys", "    Lead"]));
    keyboard.expect_armed("t3");
    keyboard.controls.set_touched(0, true);
    keyboard.send();
    keyboard.expect_leds(&[]);
    keyboard.expect_frame(&screen::detail("Cutoff", "20.0k", Some(1.0)));
    keyboard.controls.set_touched(0, false);
    keyboard.send();
    keyboard.expect_page("Keys");

    keyboard.press(&[Button::Track]);
    keyboard.expect_leds(&[(Button::Track, Level::Bright)]);
    keyboard.expect_frame(&screen::message(&["    Bass", ">   Keys", "    Lead"]));
    keyboard.press(&[Button::Track]);
    keyboard.expect_leds(&[]);
    keyboard.expect_page("Keys");
}

#[test]
fn track_view_shows_four_rows_and_expires_after_five_idle_seconds() {
    let mut keyboard = Keyboard::new();
    for name in ["Pad", "Brass"] {
        keyboard.execute(Command::parse_text("track add", &[name]).unwrap());
    }
    keyboard.press(&[Button::Track]);
    let track = (Button::Track, Level::Bright);
    keyboard.expect_leds(&[track]);
    keyboard.expect_frame(&screen::message(&[
        ">   Bass", "    Keys", "    Lead", "    Pad",
    ]));
    let start = Instant::now();
    keyboard.turn_encoder(4);
    keyboard.expect_frame(&screen::message(&[
        "    Keys",
        "    Lead",
        "    Pad",
        ">   Brass",
    ]));
    keyboard
        .peer
        .set_read_timeout(Some(Duration::from_secs(7)))
        .unwrap();
    keyboard.expect_leds(&[]);
    keyboard.expect_page("Brass");
    assert!(start.elapsed() >= Duration::from_secs(5));
}

#[test]
fn shifted_page_buttons_edit_the_selected_track_and_follow_other_callers() {
    let mut keyboard = Keyboard::new();
    let mute = (Button::PageLeft, Level::Bright);
    let solo = (Button::PageRight, Level::Bright);
    let shift = (Button::Shift, Level::Bright);
    keyboard.press(&[Button::Down]);
    keyboard.expect_page("Keys");
    let track = "t3";
    let original_depth = keyboard.session.status().undo_depth;
    let session = keyboard.session.clone();
    let flags = || {
        let project = session.snapshot();
        let selected = project.track(track).expect("the Keys track exists");
        (selected.muted(), selected.soloed())
    };

    keyboard.press(&[Button::Shift, Button::PageLeft]);
    keyboard.expect_leds(&[shift, mute]);
    keyboard.expect_leds(&[mute]);
    assert_eq!(flags(), (true, false));
    assert_eq!(keyboard.session.status().undo_depth, original_depth + 1);
    keyboard.press(&[Button::Shift, Button::PageLeft]);
    keyboard.expect_leds(&[shift]);
    keyboard.expect_leds(&[]);
    assert_eq!(flags(), (false, false));
    assert_eq!(keyboard.session.status().undo_depth, original_depth + 2);
    keyboard.execute(Command::Undo);
    keyboard.expect_leds(&[mute]);
    assert_eq!(flags(), (true, false));

    keyboard.press(&[Button::Shift, Button::PageRight]);
    keyboard.expect_leds(&[shift, mute, solo]);
    keyboard.expect_leds(&[mute, solo]);
    assert_eq!(flags(), (true, true));
    assert_eq!(keyboard.session.status().undo_depth, original_depth + 2);
    keyboard.press(&[Button::Track]);
    keyboard.expect_leds(&[mute, solo, (Button::Track, Level::Bright)]);
    keyboard.expect_frame(&screen::message(&["    Bass", ">MS Keys", "    Lead"]));

    keyboard.execute(Command::TrackMute {
        track: track.into(),
        on: Some(false),
    });
    keyboard.expect_leds(&[solo, (Button::Track, Level::Bright)]);
    keyboard.expect_frame(&screen::message(&["    Bass", "> S Keys", "    Lead"]));
    keyboard.press(&[Button::Up]);
    keyboard.expect_leds(&[(Button::Track, Level::Bright)]);
    keyboard.expect_frame(&screen::message(&[">   Bass", "  S Keys", "    Lead"]));
}

#[test]
fn plugin_button_shows_editor_errors_and_switches_knob_routing() {
    let mut keyboard = Keyboard::new();
    let start = Instant::now();
    keyboard.press(&[Button::Plugin]);
    keyboard.expect_frame(&screen::message(&["No plugin editor"]));
    keyboard.expect_page("Bass");
    assert!(start.elapsed() >= Duration::from_secs(1));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clap.ffp");
    fs::write(&path, include_bytes!("fixtures/plugin-track.ffp")).unwrap();
    keyboard.execute(Command::parse_text("open", &[path.to_str().unwrap(), "--discard"]).unwrap());
    // Opening clears the undo history. The missing plugins have no available presets.
    keyboard.expect_report(&led_report(MODEL, false, &[]));
    // Without the fixture installed, the knob page reports the parameter list error first.
    keyboard.expect_frame(&screen::message(&["clap_unavailable"]));
    keyboard.expect_page("Gate");
    let error = keyboard
        .session
        .execute(
            Command::PluginShow {
                target: "t1".into(),
            }
            .into(),
        )
        .result
        .unwrap_err();
    assert_eq!(error.code, "clap_editor_no_live_instance");
    keyboard.press(&[Button::Plugin]);
    keyboard.expect_frame(&screen::message(&[&error.message]));
    keyboard.expect_page("Gate");

    let shift = (Button::Shift, Level::Bright);
    let plugin = (Button::Plugin, Level::Bright);
    let track = (Button::Track, Level::Bright);
    let mute = (Button::PageLeft, Level::Bright);
    let expect_leds = |keyboard: &Keyboard, changes: &[_]| {
        keyboard.expect_report(&led_report(MODEL, false, changes));
    };
    keyboard.press(&[Button::Shift, Button::Plugin]);
    keyboard.expect_report(&midi_mode());
    expect_leds(&keyboard, &[shift, plugin]);
    expect_leds(&keyboard, &[plugin]);
    keyboard.expect_frame(&screen::message(&["Knobs send MIDI"]));

    keyboard.press(&[Button::Track]);
    expect_leds(&keyboard, &[plugin, track]);
    keyboard.expect_frame(&screen::message(&[">   Gate", " M  Missing"]));
    let revision = keyboard.session.status().revision;
    keyboard.controls.set_knob(0, 16);
    keyboard.controls.set_touched(0, true);
    keyboard.send();
    keyboard.turn_encoder(1);
    expect_leds(&keyboard, &[plugin, track, mute]);
    keyboard.expect_frame(&screen::message(&["    Gate", ">M  Missing"]));
    assert_eq!(keyboard.session.status().revision, revision);

    keyboard.press(&[Button::Shift, Button::Plugin]);
    keyboard.expect_report(&host_mode());
    expect_leds(&keyboard, &[shift, mute]);
    expect_leds(&keyboard, &[mute]);
    keyboard.expect_frame(&screen::message(&["clap_unavailable"]));
    keyboard.expect_page("Missing");
}
