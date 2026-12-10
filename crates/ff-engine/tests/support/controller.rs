use ff_kontrol::{Button, Leds, Level, models::Model, report};

pub(crate) fn led_report(model: Model, changes: &[(Button, Level)]) -> Vec<u8> {
    let mut leds = Leds::default();
    for button in [
        Button::Shift,
        Button::Loop,
        Button::Metro,
        Button::Tempo,
        Button::Play,
        Button::Rec,
        Button::Stop,
        Button::Track,
        Button::PageLeft,
        Button::PageRight,
        Button::Plugin,
    ] {
        leds.set(button, Level::Dim);
    }
    for &(button, level) in changes {
        leds.set(button, level);
    }
    report(model, &leds)
}
