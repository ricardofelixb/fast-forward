//! Exercise the reference input layouts without a keyboard.

#![forbid(unsafe_code)]

use ff_kontrol::{Button, Controls, ReportError, encode, models::Model, parse};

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
