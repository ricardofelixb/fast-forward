//! Komplete Kontrol pages and detents for built-in patches.
#![forbid(unsafe_code)]

#[path = "support/controller.rs"]
mod controller;

use std::{
    collections::BTreeSet,
    os::unix::net::UnixDatagram,
    thread,
    time::{Duration, Instant},
};

use ff_core::{Command, Document, Project, factory_patches, init_patch};
use ff_engine::{Controller, Knob, KnobMap, Session, SessionHandle, audio::AudioOptions};
use ff_kontrol::{Button, Controls, Level, encode, host_mode, models::Model, screen};
use serde_json::json;

#[test]
fn first_page_uses_curated_slots_and_fills_the_missing_lfo_slot() {
    let mut doc = Document::new(Project::new("song"));
    doc.execute(Command::PatchNew {
        name: "local".into(),
        from: Some("factory:init".into()),
    })
    .unwrap();
    let curated = [
        "filter1.cutoff",
        "filter1.resonance",
        "env1.attack",
        "env1.decay",
        "env1.sustain",
        "env1.release",
        "osc1.wave",
        "amp1.gain",
    ];
    let init = KnobMap::new(doc.project().patch("factory:init").unwrap());
    assert_eq!(
        init.page(0).iter().map(Knob::parameter).collect::<Vec<_>>(),
        curated
    );
    assert_eq!(init.page(1)[0].parameter(), "osc1.octave");

    doc.execute(Command::parse_text("block add", &["local", "lfo"]).unwrap())
        .unwrap();
    let map = KnobMap::new(doc.project().patch("local").unwrap());
    let mut curated = curated;
    curated[6] = "lfo1.rate";
    assert_eq!(
        map.page(0).iter().map(Knob::parameter).collect::<Vec<_>>(),
        curated
    );
    assert_eq!(map.page(1)[0].parameter(), "osc1.wave");
}

#[test]
fn factory_pages_expose_each_eligible_parameter_once_with_short_unique_labels() {
    use ff_core::BlockParamType::{Choice, Float, Integer};

    for patch in factory_patches() {
        let map = KnobMap::new(patch);
        let mut labels = BTreeSet::new();
        let mut addresses = BTreeSet::new();
        for page in 0..map.pages() {
            assert!(map.page(page).len() <= 8);
            for knob in map.page(page) {
                let label = knob.label().name;
                assert!(label.len() <= 8, "{}: {label}", patch.name());
                assert!(labels.insert(label.clone()), "{}: {label}", patch.name());
                assert!(addresses.insert(knob.parameter().to_owned()));
            }
        }
        let expected = patch.blocks().iter().flat_map(|block| {
            block
                .kind()
                .spec()
                .params
                .iter()
                .filter(|param| matches!(param.ty, Float { .. } | Integer { .. } | Choice { .. }))
                .map(|param| format!("{}.{}", block.id(), param.name))
        });
        assert_eq!(addresses, expected.collect());
    }
}

#[test]
fn detents_start_at_the_current_value_and_clamp_without_wrapping() {
    let mut doc = Document::new(Project::new("song"));
    for (command, args) in [
        ("patch new", &["local", "--from", "factory:init"][..]),
        ("block set", &["local", "filter1.cutoff", "2000"]),
        ("block set", &["local", "osc1.wave", "square"]),
    ] {
        doc.execute(Command::parse_text(command, args).unwrap())
            .unwrap();
    }
    let map = KnobMap::new(doc.project().patch("local").unwrap());
    let cutoff = &map.page(0)[0];
    let expected = 2000.0 * 1000.0_f64.powf(0.03);
    assert!((cutoff.stepped(3).unwrap().as_f64().unwrap() - expected).abs() < 1e-9);
    assert_eq!(cutoff.stepped(300), Some(json!(20_000.0)));
    let label = cutoff.label();
    assert_eq!(label.value, "2.0k");
    assert!((label.fraction.unwrap() - 2.0 / 3.0).abs() < 1e-6);
    assert_eq!(map.page(0)[3].label().value, "100ms");
    assert_eq!(map.page(0)[4].label().value, "0.70");
    let wave = &map.page(0)[6];
    assert_eq!(wave.stepped(1), Some(json!("triangle")));
    assert_eq!(wave.stepped(9), Some(json!("triangle")));
    assert_eq!(wave.stepped(-9), Some(json!("saw")));
    let octave = &map.page(1)[0];
    assert_eq!(octave.label().value, "0");
    assert_eq!(octave.stepped(-2), Some(json!(-2)));
}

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
        .expect("start a silent session");
        for (name, patch) in [
            ("Bass", "factory:init"),
            ("Lead", "factory:init"),
            ("Kit", "factory:drums"),
        ] {
            session
                .execute(
                    Command::TrackAdd {
                        name: Some(name.into()),
                        patch: Some(patch.into()),
                        audio: false,
                        position: None,
                    }
                    .into(),
                )
                .result
                .expect("add a track");
        }
        let (device, peer) = UnixDatagram::pair().expect("connect a test device");
        peer.set_read_timeout(Some(TIMEOUT))
            .expect("set report timeout");
        let controller = Controller::start_with_device(session.clone(), MODEL, device);
        let keyboard = Self {
            _controller: controller,
            session,
            peer,
            controls: Controls::default(),
        };
        keyboard.send();
        assert_eq!(keyboard.receive(), host_mode());
        assert_eq!(
            keyboard.receive(),
            controller::led_report(MODEL, true, &[(Button::Undo, Level::Dim)])
        );
        keyboard.expect_frame(&controller::patch_page("Bass", Some(init_patch()), 1));
        keyboard
    }

    fn execute(&self, command: Command) {
        self.session
            .execute(command.into())
            .result
            .expect("apply a session command");
    }

    fn send(&self) {
        self.peer
            .send(&encode(MODEL, &self.controls))
            .expect("send a control report");
    }

    fn press(&mut self, button: Button) {
        self.controls.set_button(button, true);
        self.send();
        self.controls.set_button(button, false);
        self.send();
    }

    fn touch(&mut self, knob: u8, on: bool) {
        self.controls.set_touched(knob, on);
        self.send();
    }

    fn turn(&mut self, knob: u8, position: u16) {
        self.controls.set_knob(knob, position);
        self.send();
    }

    fn receive(&self) -> Vec<u8> {
        let mut packet = [0; 1024];
        let length = self.peer.recv(&mut packet).expect("receive a report");
        packet[..length].to_vec()
    }

    fn expect_frame(&self, frame: &screen::Frame) {
        let packets = screen::reports(MODEL, frame);
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let packet = self.receive();
            if packet[0] == packets[0][0] {
                let bottom = self.receive();
                if packet == packets[0] && bottom == packets[1] {
                    return;
                }
            }
            assert!(
                Instant::now() < deadline,
                "missing screen frame:\n{}",
                frame.to_ascii()
            );
        }
    }

    fn wait_for_edit(&self, revision: u64) {
        let deadline = Instant::now() + TIMEOUT;
        while self.session.status().revision < revision {
            assert!(Instant::now() < deadline, "missing revision {revision}");
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn midi_mode_ignores_hid_turns_on_a_factory_patch() {
    let mut keyboard = Keyboard::new();
    let before = keyboard.session.status();
    keyboard.controls.set_button(Button::Shift, true);
    keyboard.press(Button::Plugin);
    keyboard.controls.set_button(Button::Shift, false);
    keyboard.send();
    keyboard.expect_frame(&screen::message(&["Knobs send MIDI"]));

    keyboard.touch(0, true);
    keyboard.turn(0, 992); // A negative Cutoff detent would edit factory:init in host mode.
    keyboard.touch(0, false);
    keyboard.press(Button::Track);
    keyboard.expect_frame(&screen::message(&[">   Bass", "    Lead", "    Kit"]));

    let after = keyboard.session.status();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.undo_depth, before.undo_depth);
    let project = keyboard.session.snapshot();
    assert_eq!(project.track("t1").unwrap().patch(), Some("factory:init"));
    assert_eq!(project.patches().len(), 0);
}

#[test]
fn the_first_gesture_copies_the_factory_patch_and_undo_removes_the_copy() {
    let mut keyboard = Keyboard::new();
    let before = keyboard.session.status();
    keyboard.turn(0, 8); // Cutoff starts at its maximum and shouldn't copy the patch yet.
    keyboard.expect_frame(&screen::detail("Cutoff", "20.0k", Some(1.0)));
    assert_eq!(keyboard.session.status().undo_depth, before.undo_depth);
    keyboard.turn(0, 0); // One negative detent.
    keyboard.wait_for_edit(before.revision + 1);
    keyboard.turn(0, 984); // Two more detents in the same gesture, wrapping from 0.
    keyboard.wait_for_edit(before.revision + 2);
    let project = keyboard.session.snapshot();
    assert_eq!(project.track("t1").unwrap().patch(), Some("init-1"));
    let cutoff = project.patch("init-1").unwrap().blocks()[1]
        .value("cutoff")
        .unwrap()
        .as_f64()
        .unwrap();
    assert!((cutoff - 20_000.0 * 1000.0_f64.powf(-0.03)).abs() < 1e-8);
    assert_eq!(keyboard.session.status().undo_depth, before.undo_depth + 1);
    keyboard.execute(Command::Undo);
    let project = keyboard.session.snapshot();
    assert_eq!(project.track("t1").unwrap().patch(), Some("factory:init"));
    assert_eq!(project.patches().len(), 0);
}

#[test]
fn releasing_or_pausing_a_knob_starts_a_new_undo_step() {
    let mut keyboard = Keyboard::new();
    let before = keyboard.session.status();
    keyboard.touch(1, true);
    keyboard.turn(1, 8);
    keyboard.wait_for_edit(before.revision + 1);
    keyboard.touch(1, false);
    keyboard.touch(1, true);
    keyboard.turn(1, 16);
    keyboard.wait_for_edit(before.revision + 2);
    assert_eq!(keyboard.session.status().undo_depth, before.undo_depth + 2);

    thread::sleep(Duration::from_millis(1_550));
    keyboard.turn(1, 24);
    keyboard.wait_for_edit(before.revision + 3);
    assert_eq!(keyboard.session.status().undo_depth, before.undo_depth + 3);
    keyboard.execute(Command::Undo);
    keyboard.execute(Command::Undo);
    assert_eq!(
        keyboard.session.snapshot().track("t1").unwrap().patch(),
        Some("init-1")
    );
    keyboard.execute(Command::Undo);
    assert_eq!(
        keyboard.session.snapshot().track("t1").unwrap().patch(),
        Some("factory:init")
    );
}

#[test]
fn using_another_page_track_or_knob_separates_undo_steps() {
    let mut keyboard = Keyboard::new();
    let before = keyboard.session.status();
    keyboard.turn(1, 8);
    keyboard.wait_for_edit(before.revision + 1);

    keyboard.press(Button::PageRight);
    keyboard.press(Button::PageLeft);
    keyboard.turn(1, 16);
    keyboard.wait_for_edit(before.revision + 2);
    assert_eq!(keyboard.session.status().undo_depth, before.undo_depth + 2);

    keyboard.press(Button::Down);
    keyboard.press(Button::Up);
    keyboard.turn(1, 24);
    keyboard.wait_for_edit(before.revision + 3);
    assert_eq!(keyboard.session.status().undo_depth, before.undo_depth + 3);

    keyboard.touch(0, true);
    keyboard.turn(1, 32);
    keyboard.wait_for_edit(before.revision + 4);
    assert_eq!(keyboard.session.status().undo_depth, before.undo_depth + 4);
}

#[test]
fn pages_are_remembered_per_track_and_kits_have_no_knobs() {
    let mut keyboard = Keyboard::new();
    let before = keyboard.session.status();
    keyboard.press(Button::PageRight);
    keyboard.expect_frame(&controller::patch_page("Bass", Some(init_patch()), 2));
    keyboard.press(Button::Down);
    keyboard.expect_frame(&controller::patch_page("Lead", Some(init_patch()), 1));
    keyboard.press(Button::Down);
    let mut kit = screen::page("Kit", 1, 1, &std::array::from_fn(|_| None));
    kit.text(0, 7, "Kit: no knobs", 1);
    keyboard.expect_frame(&kit);
    keyboard.turn(0, 8);
    keyboard.press(Button::Up);
    keyboard.expect_frame(&controller::patch_page("Lead", Some(init_patch()), 1));
    keyboard.press(Button::Up);
    keyboard.expect_frame(&controller::patch_page("Bass", Some(init_patch()), 2));
    keyboard.press(Button::PageLeft);
    keyboard.expect_frame(&controller::patch_page("Bass", Some(init_patch()), 1));
    assert_eq!(keyboard.session.status().undo_depth, before.undo_depth);
}

#[test]
fn an_external_edit_refreshes_the_page_and_the_held_knob_detail() {
    let mut keyboard = Keyboard::new();
    keyboard
        .execute(Command::parse_text("patch new", &["local", "--from", "factory:init"]).unwrap());
    keyboard.execute(Command::parse_text("track patch", &["t1", "local"]).unwrap());
    let edit = |cutoff: f64| Command::BlockSet {
        patch: "local".into(),
        parameter: "filter1.cutoff".into(),
        value: json!(cutoff),
    };
    keyboard.execute(edit(20.0));
    let project = keyboard.session.snapshot();
    keyboard.expect_frame(&controller::patch_page(
        "Bass",
        project.patch("local").ok(),
        1,
    ));
    keyboard.touch(0, true);
    keyboard.expect_frame(&screen::detail("Cutoff", "20Hz", Some(0.0)));
    keyboard.execute(edit(20_000.0));
    keyboard.expect_frame(&screen::detail("Cutoff", "20.0k", Some(1.0)));
    let start = Instant::now();
    keyboard.touch(0, false);
    let project = keyboard.session.snapshot();
    keyboard.expect_frame(&controller::patch_page(
        "Bass",
        project.patch("local").ok(),
        1,
    ));
    assert!(start.elapsed() >= Duration::from_secs(1));
}
