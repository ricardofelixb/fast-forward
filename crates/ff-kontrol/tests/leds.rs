//! Check the output report bytes documented in PROTOCOL.md.

#![forbid(unsafe_code)]

use ff_kontrol::{Button, Leds, Level, host_mode, midi_mode, models::Model, report};

const MODELS: [Model; 4] = [Model::M32, Model::A25, Model::A49, Model::A61];

#[test]
fn led_report_encodes_every_index_and_level() {
    // PROTOCOL.md uses bits 0–20 as LED indices, starting just after the report ID.
    let buttons = [
        Button::Shift,
        Button::Scale,
        Button::Arp,
        Button::Undo,
        Button::Quantize,
        Button::Ideas,
        Button::Loop,
        Button::Metro,
        Button::Tempo,
        Button::Play,
        Button::Rec,
        Button::Stop,
        Button::PresetUp,
        Button::PresetDown,
        Button::PageLeft,
        Button::PageRight,
        Button::Browser,
        Button::Plugin,
        Button::Track,
        Button::OctaveDown,
        Button::OctaveUp,
    ];
    let mut reference = [0; 22];
    reference[0] = 0x80;
    let mut leds = Leds::default();
    for (index, button) in buttons.into_iter().enumerate() {
        assert!(button.has_led(), "{button:?}");
        for (level, byte) in [
            (Level::Dim, 0x7c),
            (Level::Bright, 0x7f),
            (Level::Off, 0x00),
        ] {
            leds.set(button, level);
            reference[index + 1] = byte;
            for model in MODELS {
                assert_eq!(
                    report(model, &leds),
                    reference,
                    "{model:?} {button:?} {level:?}"
                );
            }
        }
    }
}

#[test]
fn four_d_buttons_do_not_change_the_led_report() {
    let mut leds = Leds::default();
    let mut reference = [0; 22];
    reference[0] = 0x80;
    for button in [
        Button::Up,
        Button::Left,
        Button::Right,
        Button::Down,
        Button::Press,
    ] {
        assert!(!button.has_led(), "{button:?}");
        leds.set(button, Level::Bright);
        for model in MODELS {
            assert_eq!(report(model, &leds), reference, "{model:?} {button:?}");
        }
    }
}

#[test]
fn routing_reports_use_the_documented_bytes() {
    assert_eq!(host_mode(), [0xa0, 0x03, 0x04]);
    assert_eq!(midi_mode(), [0xa0, 0x07, 0x00]);
}
