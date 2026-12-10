//! Exercise the reference input layouts without a keyboard.

#![forbid(unsafe_code)]

use ff_kontrol::{Button, Controls, Decoder, Event, ReportError, encode, models::Model, parse};

// PROTOCOL.md: length and 4-D dial byte, including the report ID.
const LAYOUTS: [(Model, usize, usize); 2] = [(Model::M32, 38, 24), (Model::A49, 30, 28)];

fn idle_report(length: usize) -> Vec<u8> {
    let mut report = vec![0; length];
    report[0] = 0x01;
    report
}

#[test]
fn control_state_round_trips_the_documented_fields() {
    let mut controls = Controls::default();
    controls.set_button(Button::Play, true);
    controls.set_button(Button::Press, true);
    controls.set_touched(0, true);
    controls.set_touched(7, true);
    controls.set_knob(0, 0x123);
    controls.set_knob(7, 0x2ab);
    controls.set_encoder(9);

    for (model, length, dial) in LAYOUTS {
        let mut reference = idle_report(length);
        reference[2] = 0x02; // Play at bit 9.
        reference[4] = 0x02; // Touch 1 at bit 25.
        reference[5] = 0x03; // Touch 8 and 4-D press at bits 32 and 33.
        reference[6..8].copy_from_slice(&[0x23, 0x01]);
        reference[20..22].copy_from_slice(&[0xab, 0x02]);
        reference[dial] = 9;
        assert_eq!(encode(model, &controls), reference, "{model:?}");

        // Unknown flags and the M32 dial byte's upper nibble are not controls.
        reference[5] |= 0x04;
        if model == Model::M32 {
            reference[dial] |= 0xb0;
        }
        let parsed = parse(model, &reference).unwrap();
        assert_eq!(parsed, controls, "{model:?}");
        assert_eq!(parse(model, &encode(model, &parsed)), Ok(parsed));
    }
}

#[test]
fn parse_rejects_wrong_id_and_length() {
    for (model, length, _) in LAYOUTS {
        let mut report = idle_report(length);
        report[0] = 0x02;
        assert!(matches!(parse(model, &report), Err(ReportError::Id { .. })));
        report[0] = 0x01;
        assert!(matches!(
            parse(model, &report[..length - 1]),
            Err(ReportError::Length { .. })
        ));
        report.push(0);
        assert!(matches!(
            parse(model, &report),
            Err(ReportError::Length { .. })
        ));
        assert!(matches!(parse(model, &[]), Err(ReportError::Length { .. })));
    }
}

#[test]
fn decoder_uses_the_first_valid_report_as_its_baseline() {
    for (model, length, dial) in LAYOUTS {
        let idle = idle_report(length);
        let mut decoder = Decoder::new(model);
        let mut events = Vec::new();
        for _ in 0..2 {
            decoder.feed(&idle, &mut events);
        }
        assert!(events.is_empty(), "{model:?}");

        let mut decoder = Decoder::new(model);
        let mut held = idle;
        held[2] = 0x02;
        held[4] = 0x02;
        held[6] = 40;
        held[dial] = 12;
        decoder.feed(&held[..length - 1], &mut events);
        decoder.feed(&held, &mut events);
        let mut wrong_id = held.clone();
        wrong_id[0] = 0x02;
        wrong_id[2] = 0;
        decoder.feed(&wrong_id, &mut events);
        decoder.feed(&held, &mut events);
        assert!(events.is_empty(), "{model:?}");

        held[2] = 0;
        decoder.feed(&held, &mut events);
        assert_eq!(events, [Event::Released(Button::Play)], "{model:?}");
    }
}

#[test]
fn buttons_emit_one_event_per_edge_at_the_documented_bits() {
    // PROTOCOL.md lists bits 0 through 24 in this order, then bit 33.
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
        Button::Up,
        Button::Left,
        Button::Right,
        Button::Down,
        Button::Press,
    ];
    for (model, length, _) in LAYOUTS {
        let idle = idle_report(length);
        let mut decoder = Decoder::new(model);
        let mut events = Vec::new();
        decoder.feed(&idle, &mut events);
        for (bit, button) in (0..25).chain([33]).zip(buttons) {
            let mut held = idle.clone();
            held[1 + bit / 8] = 1 << (bit % 8);
            decoder.feed(&held, &mut events);
            decoder.feed(&held, &mut events);
            decoder.feed(&idle, &mut events);
            assert_eq!(
                events,
                [Event::Pressed(button), Event::Released(button)],
                "{model:?} {button:?}"
            );
            events.clear();
        }
    }
}

#[test]
fn touches_emit_one_event_per_edge_at_bits_25_through_32() {
    for (model, length, _) in LAYOUTS {
        let idle = idle_report(length);
        let mut decoder = Decoder::new(model);
        let mut events = Vec::new();
        decoder.feed(&idle, &mut events);
        for knob in 0_u8..8 {
            let mut held = idle.clone();
            let bit = usize::from(knob) + 25;
            held[1 + bit / 8] = 1 << (bit % 8);
            decoder.feed(&held, &mut events);
            decoder.feed(&held, &mut events);
            decoder.feed(&idle, &mut events);
            assert_eq!(
                events,
                [
                    Event::Touched { knob, on: true },
                    Event::Touched { knob, on: false },
                ],
                "{model:?} knob {knob}"
            );
            events.clear();
        }
    }
}

fn feed_knobs(model: Model, length: usize, positions: &[(u16, u16)]) -> Vec<Event> {
    let mut decoder = Decoder::new(model);
    let mut events = Vec::new();
    let mut report = idle_report(length);
    for (first, last) in positions {
        report[6..8].copy_from_slice(&first.to_le_bytes());
        report[20..22].copy_from_slice(&last.to_le_bytes());
        decoder.feed(&report, &mut events);
    }
    events
}

#[test]
fn knob_turns_keep_direction_at_wrap_and_batch_fast_detents() {
    for (model, length, _) in LAYOUTS {
        let positions = [994, 2, 10, 18, 10, 2, 994, 66, 994].map(|position| (position, 0));
        let expected = [1, 1, 1, -1, -1, -1, 9, -9].map(|steps| Event::Turned { knob: 0, steps });
        assert_eq!(feed_knobs(model, length, &positions), expected, "{model:?}");
    }
}

#[test]
fn knob_remainders_accumulate_independently_and_cancel_on_reversal() {
    for (model, length, _) in LAYOUTS {
        let positions = [
            (0, 0),
            (5, 7),
            (2, 7),
            (2, 8),
            (8, 8),
            (8, 1),
            (8, 0),
            (0, 0),
        ];
        let expected =
            [(7, 1), (0, 1), (7, -1), (0, -1)].map(|(knob, steps)| Event::Turned { knob, steps });
        assert_eq!(feed_knobs(model, length, &positions), expected, "{model:?}");
    }
}

#[test]
fn knob_half_range_delta_is_negative() {
    for (model, length, _) in LAYOUTS {
        assert_eq!(
            feed_knobs(model, length, &[(0, 0), (500, 0), (496, 0)]),
            [
                Event::Turned {
                    knob: 0,
                    steps: -62
                },
                Event::Turned { knob: 0, steps: -1 }
            ],
            "{model:?}"
        );
    }
}

#[test]
fn encoder_wraps_at_16_on_both_models() {
    for (model, length, dial) in LAYOUTS {
        let mut decoder = Decoder::new(model);
        let mut events = Vec::new();
        let mut report = idle_report(length);
        for (i, position) in [14_u8, 15, 0, 2, 15, 14, 6].into_iter().enumerate() {
            report[dial] = position;
            if model == Model::M32 && i % 2 == 0 {
                report[dial] |= 0xc0;
            }
            decoder.feed(&report, &mut events);
        }
        let expected = [1, 1, 2, -3, -1, -8].map(|steps| Event::Encoder { steps });
        assert_eq!(events, expected, "{model:?}");
    }
}
