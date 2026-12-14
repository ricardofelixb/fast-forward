//! The Detail drawer follows the signal path, with independently collapsible devices.
#![forbid(unsafe_code)]

#[path = "fixtures/patch.rs"]
mod patch;

use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use patch::{execute, frame, press};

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

#[test]
fn bus_cards_have_pills_and_master_limiter_is_last_and_non_removable() {
    let handle = patch::session();
    execute(&handle, "return add", &["Room", "--effect", "compressor"]);
    execute(&handle, "master effect add", &["eq"]);
    let mut ui = frame(&handle);
    press(&mut ui, Key::X);
    press(&mut ui, Key::ArrowRight);
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();

    let comp = ui.get_by_label("Collapse Compressor");
    let add = ui.get_by_label("Add effect…");
    assert!(comp.rect().right() < add.rect().left());
    assert!(ui.query_by_label("Collapse Instrument").is_none());
    ui.get_by_label("Threshold");
    ui.get_by_label("Bypass Compressor").click();
    ui.run();
    assert!(handle.snapshot().returns()[0].effects()[0].bypassed());
    ui.get_by_label("Enable Compressor").click();
    ui.run();
    assert!(!handle.snapshot().returns()[0].effects()[0].bypassed());
    ui.get_by_label("Collapse Compressor").click();
    ui.run();
    assert!(ui.query_by_label("Threshold").is_none());
    ui.get_by_label("Expand Compressor").click();
    ui.run();
    ui.get_by_label("Threshold");

    ui.get_by_label_contains("Master  ").click();
    ui.run();
    let eq = ui.get_by_label("Collapse EQ");
    let add = ui.get_by_label("Add effect…");
    let limiter = ui.get_by_label("Collapse Master Limiter");
    assert!(eq.rect().right() < add.rect().left());
    assert!(add.rect().right() < limiter.rect().left());
    assert_eq!(ui.query_all_by_label_contains("Remove ").count(), 1);
    ui.get_by_label("Gain");
    let ceiling = ui.get_by_label("Ceiling");
    assert!(ceiling.accesskit_node().is_disabled());
    assert_eq!(ceiling.accesskit_node().numeric_value(), Some(-1.0));
    ui.get_by_label("Bypass EQ").click();
    ui.run();
    assert!(handle.snapshot().master().effects()[0].bypassed());
    ui.get_by_label("Bypass Master Limiter").click();
    ui.run();
    assert!(!handle.snapshot().master().limiter);
    ui.get_by_label("Enable Master Limiter").click();
    ui.run();
    assert!(handle.snapshot().master().limiter);
}
