use std::sync::{Arc, Mutex};

use ff_core::Command;
use ff_engine::{
    Session, SessionHandle,
    input::{
        InputBackend, InputConfig, InputDevice, InputErrors, InputFailure, InputFormat,
        InputSamples, OpenedInput,
    },
};

pub const ID: &str = "fake:stereo";

type Callbacks = Vec<(InputSamples, InputErrors)>;

#[derive(Clone, Default)]
pub struct FakeInput(Arc<Mutex<Callbacks>>);

impl FakeInput {
    pub fn session() -> (Self, SessionHandle) {
        let fake = Self::default();
        let session =
            Session::start_with_input(None, false, fake.clone()).expect("start test session");
        (fake, session)
    }

    pub fn is_empty(&self) -> bool {
        self.0.lock().expect("fake input lock").is_empty()
    }

    pub fn samples(&self, stream: usize, callback: impl FnOnce(&mut InputSamples)) {
        callback(&mut self.0.lock().expect("fake input lock")[stream].0);
    }
}

impl InputBackend for FakeInput {
    fn list(&mut self) -> Result<Vec<InputDevice>, InputFailure> {
        Ok(vec![InputDevice {
            id: ID.into(),
            name: "Stereo".into(),
        }])
    }

    fn open(&mut self, id: &str) -> Result<OpenedInput, InputFailure> {
        if id != ID {
            return Err(InputFailure::NotFound);
        }
        OpenedInput::start(
            InputConfig {
                channels: 2,
                sample_rate_hz: 44_100,
                format: InputFormat::I16,
            },
            |mut samples, errors| {
                samples.i16(&[0, 0]);
                self.0
                    .lock()
                    .expect("fake input lock")
                    .push((samples, errors));
                Ok(())
            },
        )
    }
}

pub fn command(session: &SessionHandle, name: &str, args: &[&str]) -> serde_json::Value {
    session
        .execute(
            Command::parse_text(name, args)
                .expect("valid test command")
                .into(),
        )
        .result
        .expect("test command succeeds")
}

pub fn select(session: &SessionHandle) {
    command(session, "input select", &[ID]);
}
