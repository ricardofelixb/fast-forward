use ff_kontrol::{Button, Event};

#[derive(Default)]
pub(super) struct Bindings {
    shift: bool,
}

impl Bindings {
    pub(super) fn handle(&mut self, event: Event) {
        match event {
            Event::Pressed(Button::Shift) => self.shift = true,
            Event::Released(Button::Shift) => self.shift = false,
            _ => (),
        }
    }
}
