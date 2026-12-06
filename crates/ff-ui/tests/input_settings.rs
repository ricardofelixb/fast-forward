//! Exercise the Settings window with an injected input and silent output.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;

use std::sync::{Arc, Mutex, MutexGuard};

use egui::{Key, Modifiers};
use egui_kittest::{Harness, kittest::Queryable};
use ff_core::Command;
use ff_engine::{
    Session, SessionHandle,
    input::{InputBackend, InputConfig, InputDevice, InputFailure, InputFormat, OpenedInput},
};
use patch::{execute, frame};
use serde_json::Value;

const A: &str = "fake:a";
const B: &str = "fake:b";

#[derive(Default)]
struct Inventory {
    ids: Vec<&'static str>,
    opens: Vec<String>,
    lists: usize,
}

#[derive(Clone, Default)]
struct Backend(Arc<Mutex<Inventory>>);

impl Backend {
    fn inventory(&self) -> MutexGuard<'_, Inventory> {
        self.0.lock().expect("fake inventory lock is not poisoned")
    }
}

impl InputBackend for Backend {
    fn list(&mut self) -> Result<Vec<InputDevice>, InputFailure> {
        let mut inventory = self.inventory();
        inventory.lists += 1;
        Ok(inventory
            .ids
            .iter()
            .map(|&id| InputDevice {
                name: "Microphone".into(),
                id: id.into(),
            })
            .collect())
    }

    fn open(&mut self, id: &str) -> Result<OpenedInput, InputFailure> {
        let mut inventory = self.inventory();
        inventory.opens.push(id.into());
        if !inventory.ids.contains(&id) {
            return Err(InputFailure::NotFound);
        }
        OpenedInput::start(
            InputConfig {
                sample_rate_hz: if id == A { 44_100 } else { 48_000 },
                channels: 2,
                format: InputFormat::F32,
            },
            |mut samples, _| {
                samples.f32(&[0.0; 2]);
                Ok(())
            },
        )
    }
}

fn input_status(handle: &SessionHandle) -> Value {
    handle
        .execute(
            Command::parse_text("input status", &[])
                .expect("valid command")
                .into(),
        )
        .result
        .expect("input status succeeds")
}

fn open_settings(ui: &mut Harness<'_>) {
    ui.key_press_modifiers(Modifiers::CTRL, Key::Comma);
    ui.run();
}

fn click(ui: &mut Harness<'_>, label: &str) {
    ui.get_by_label(label).click();
    ui.run();
}

#[test]
fn selects_by_id_and_retries_explicitly_after_removal() {
    let backend = Backend::default();
    backend.inventory().ids = vec![B, A];
    let handle = Session::start_with_input(None, false, backend.clone()).unwrap();
    execute(&handle, "track add", &["Lead"]);
    let before = handle.status();
    let mut ui = frame(&handle);
    open_settings(&mut ui);
    click(&mut ui, "Choose input");
    ui.get_by_label("Microphone [fake:a]");
    ui.get_by_label("Microphone [fake:b]");
    assert!(backend.inventory().opens.is_empty());

    backend.inventory().ids = vec![A, B];
    click(&mut ui, "Refresh inputs");
    assert_eq!(backend.inventory().lists, 2);
    assert!(backend.inventory().opens.is_empty());
    click(&mut ui, "Microphone [fake:b]");
    let status = input_status(&handle);
    assert_eq!(status["selected"], B);
    assert_eq!(status["config"]["sample_rate_hz"], 48_000);
    ui.get_by_label("48000 Hz");
    ui.get_by_label("2 channels");

    click(&mut ui, "Choose input");
    backend.inventory().ids = vec![B];
    click(&mut ui, "Microphone [fake:a]");
    ui.get_by_label("Pinned input device not found.");
    assert_eq!(input_status(&handle)["selected"], A);
    assert_eq!(input_status(&handle)["state"], "error");
    backend.inventory().ids = vec![A, B];
    click(&mut ui, "Refresh inputs");
    assert_eq!(backend.inventory().opens, [B, A]);
    click(&mut ui, "Microphone [fake:a]");
    assert_eq!(input_status(&handle)["state"], "active");
    assert_eq!(backend.inventory().opens, [B, A, A]);
    ui.get_by_label("44100 Hz");

    click(&mut ui, "Choose input");
    patch::press(&mut ui, Key::Escape);
    ui.run();
    ui.get_by_label("Settings");
    assert!(ui.query_by_label("Refresh inputs").is_none());
    assert_eq!(input_status(&handle)["selected"], A);
    click(&mut ui, "Choose input");
    click(&mut ui, "Off");
    assert_eq!(input_status(&handle)["state"], "off");
    assert_eq!(handle.status().undo_depth, before.undo_depth);
    assert_eq!(handle.status().revision, before.revision);
    patch::press(&mut ui, Key::Escape);
    assert!(ui.query_by_label("Settings").is_none());
}
