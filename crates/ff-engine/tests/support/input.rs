use std::sync::{Arc, Mutex};

use ff_core::Command;
use ff_engine::{
    Session, SessionHandle,
    input::{
        InputBackend, InputConfig, InputDevice, InputErrors, InputFailure, InputFormat,
        InputSamples, OpenedInput,
    },
};

pub(crate) const ID: &str = "fake:stereo";

type Callbacks = Vec<(InputSamples, InputErrors)>;

#[derive(Clone)]
pub(crate) struct FakeInput {
    callbacks: Arc<Mutex<Callbacks>>,
    format: InputFormat,
}

impl FakeInput {
    pub(crate) fn session() -> (Self, SessionHandle) {
        Self::session_with_format(InputFormat::I16)
    }

    pub(crate) fn session_with_format(format: InputFormat) -> (Self, SessionHandle) {
        let fake = Self {
            callbacks: Arc::default(),
            format,
        };
        let session =
            Session::start_with_input(None, false, fake.clone()).expect("start test session");
        (fake, session)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.callbacks.lock().expect("fake input lock").is_empty()
    }

    pub(crate) fn samples(&self, stream: usize, callback: impl FnOnce(&mut InputSamples)) {
        callback(&mut self.callbacks.lock().expect("fake input lock")[stream].0);
    }

    pub(crate) fn report(&self, stream: usize, failure: InputFailure) {
        self.callbacks.lock().expect("fake input lock")[stream]
            .1
            .report(failure);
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
                format: self.format,
            },
            |mut samples, errors| {
                match self.format {
                    InputFormat::F32 => samples.f32(&[0.0; 2]),
                    InputFormat::I16 => samples.i16(&[0; 2]),
                    InputFormat::U16 => samples.u16(&[32768; 2]),
                }
                self.callbacks
                    .lock()
                    .expect("fake input lock")
                    .push((samples, errors));
                Ok(())
            },
        )
    }
}

pub(crate) fn command(session: &SessionHandle, name: &str, args: &[&str]) -> serde_json::Value {
    session
        .execute(
            Command::parse_text(name, args)
                .expect("valid test command")
                .into(),
        )
        .result
        .expect("test command succeeds")
}

pub(crate) fn select(session: &SessionHandle) {
    command(session, "input select", &[ID]);
}
