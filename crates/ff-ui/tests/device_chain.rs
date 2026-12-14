//! The Detail drawer follows the signal path, with independently collapsible devices.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use patch::{execute, frame};

#[test]
fn track_cards_follow_signal_order_and_keep_power_off_the_instrument() {
    let handle = patch::session();
    execute(&handle, "track insert add", &["t1", "eq"]);
    execute(&handle, "track insert add", &["t1", "compressor"]);
    let mut ui = frame(&handle);
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();

    let instrument = ui.get_by_label("Collapse Instrument");
    let eq = ui.get_by_label("Collapse EQ");
    assert!(instrument.rect().right() < eq.rect().left());
    assert_eq!(
        eq.rect().top(),
        ui.get_by_label("Collapse Compressor").rect().top()
    );
    assert_eq!(ui.query_all_by_label_contains("Bypass ").count(), 2);

    eq.click();
    ui.run();
    let collapsed = ui.get_by_label("Expand EQ");
    assert!(collapsed.rect().width() < ui.get_by_label("Collapse Compressor").rect().width());
    collapsed.click();
    ui.run();
    ui.get_by_label("Bypass EQ").click();
    ui.run();
    assert!(handle.snapshot().tracks()[0].inserts()[0].bypassed());
    ui.get_by_label("Enable EQ").click();
    ui.run();
    assert!(!handle.snapshot().tracks()[0].inserts()[0].bypassed());
}
