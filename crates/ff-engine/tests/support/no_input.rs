use ff_engine::input::{InputBackend, InputDevice, InputFailure, OpenedInput};

pub(crate) struct NoInput;

impl InputBackend for NoInput {
    fn list(&mut self) -> Result<Vec<InputDevice>, InputFailure> {
        Ok(Vec::new())
    }

    fn open(&mut self, _: &str) -> Result<OpenedInput, InputFailure> {
        Err(InputFailure::NotFound)
    }
}
