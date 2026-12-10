use ff_core::Patch;
use ff_engine::KnobMap;
use ff_kontrol::{Button, Leds, Level, models::Model, report, screen};

pub(crate) fn led_report(model: Model, presets: bool, changes: &[(Button, Level)]) -> Vec<u8> {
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
    if presets {
        leds.set(Button::PresetUp, Level::Dim);
        leds.set(Button::PresetDown, Level::Dim);
    }
    for &(button, level) in changes {
        leds.set(button, level);
    }
    report(model, &leds)
}

pub(crate) fn patch_page(track: &str, patch: Option<&Patch>, page: usize) -> screen::Frame {
    if let Some(patch) = patch {
        let map = KnobMap::new(patch);
        let knobs = map.page(page - 1);
        let labels = std::array::from_fn(|i| knobs.get(i).map(ff_engine::Knob::label));
        screen::page(
            &format!("{track}  {}", patch.name()),
            page,
            map.pages(),
            &labels,
        )
    } else {
        let mut frame = screen::page(track, 1, 1, &std::array::from_fn(|_| None));
        frame.text(0, 7, "No sound", 1);
        frame
    }
}
