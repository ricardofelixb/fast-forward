//! The Detail drawer follows the signal path, with independently collapsible devices.
#![forbid(unsafe_code)]

#[path = "../../ff-engine/tests/support/no_input.rs"]
mod no_input;
#[path = "fixtures/patch.rs"]
mod patch;

use std::{
    thread,
    time::{Duration, Instant},
};

use egui::{Key, Modifiers, Shape, vec2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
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
    ui.get_by_label("Bypass EQ").click();
    ui.run();
    assert!(handle.snapshot().tracks()[0].inserts()[0].bypassed());
    ui.get_by_label("Enable EQ").click();
    ui.run();
    assert!(!handle.snapshot().tracks()[0].inserts()[0].bypassed());
    ui.get_by_label("Expand EQ").click();
    ui.run();
    ui.get_by_label("Collapse EQ");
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

#[test]
fn device_meter_slots_use_the_selected_strip_and_paint_reduction_downward() {
    let handle = patch::session();
    execute(&handle, "track insert add", &["t1", "compressor"]);
    execute(&handle, "return add", &["Room", "--effect", "compressor"]);
    execute(&handle, "master effect add", &["compressor"]);
    let project = handle.snapshot();
    let track = project.tracks()[0].inserts()[0].id();
    let ret = project.returns()[0].effects()[0].id();
    let master = project.master().effects()[0].id();
    let mut app = None;
    let mut ui = Harness::builder()
        .with_size(vec2(940.0, 760.0))
        .build_ui(|ui| {
            let app = app.get_or_insert_with(|| {
                ff_ui::App::new(
                    ui.ctx(),
                    handle.clone(),
                    ff_ui::UiOptions {
                        parse_line: |line| anyhow::bail!("unexpected prompt: {line}"),
                        controller: None,
                    },
                )
            });
            app.show_with_meter_reading(ui, |frame| {
                frame.set_levels([("t1", [0.0; 2]), ("r1", [0.0; 2])], [0.25; 2], -3.0);
                frame.set_stages(
                    [
                        ("t1", [0.5, 0.25]),
                        ("r1", [1.0, 0.25]),
                        ("master", [0.25, 0.125]),
                    ],
                    [
                        ("t1", track, [0.125, 0.063], Some(-8.0)),
                        ("r1", ret, [0.25, 0.125], Some(-10.0)),
                        ("master", master, [0.5, 0.25], Some(-12.0)),
                    ],
                );
            });
        });
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();
    for (input, output, reduction) in [
        ("-6.0 dBFS", "-18.1 dBFS", -8.0),
        ("0.0 dBFS", "-12.0 dBFS", -10.0),
        ("-12.0 dBFS", "-6.0 dBFS", -12.0),
    ] {
        let before = ui.get_by_label("Chain input meter");
        let after = ui.get_by_label("Compressor output meter");
        let compressor = ui.get_by_label("Collapse Compressor");
        assert!(before.rect().right() < compressor.rect().left());
        assert!(after.rect().left() > compressor.rect().right());
        assert_eq!(before.value().as_deref(), Some(input));
        assert_eq!(after.value().as_deref(), Some(output));
        assert_reduction(&ui, "Compressor gain reduction", reduction);
        match reduction {
            -8.0 => ui.get_by_label_contains("r1 Room").click(),
            -10.0 => ui.get_by_label_contains("Master  ").click(),
            _ => {
                assert_reduction(&ui, "Master Limiter gain reduction", -3.0);
                let limiter = ui.get_by_label("Collapse Master Limiter");
                let output = ui.get_by_label("Master Limiter output meter");
                assert!(output.rect().left() > limiter.rect().right());
                assert_eq!(output.value().as_deref(), Some("-12.0 dBFS"));
            }
        }
        ui.run();
    }
}

#[test]
fn detail_watches_the_first_open_eq_and_falls_back_when_live_audio_stops() {
    let handle = ff_engine::Session::start_with_input(None, false, no_input::NoInput).unwrap();
    for (command, args) in [
        ("track add", &["Lead"][..]),
        ("track add", &["Bass"]),
        ("note add", &["t1", "C4", "0", "4"]),
        ("loop set", &["0", "4"]),
        ("loop on", &[]),
        ("track insert add", &["t1", "eq"]),
        ("track insert add", &["t1", "eq"]),
    ] {
        execute(&handle, command, args);
    }
    let mut ui = frame(&handle);
    assert_eq!(handle.watched_eq(), None);
    ui.key_press_modifiers(Modifiers::ALT, Key::E);
    ui.run();
    let watch = |id: &str| Some(("t1".into(), id.into()));
    assert_eq!(handle.watched_eq(), watch("i1"));
    wait_for_spectrum(&mut ui, "Track spectrum");
    execute(&handle, "play", &[]);
    wait_for_spectrum(&mut ui, "Live EQ spectrum");
    execute(&handle, "stop", &[]);
    wait_for_spectrum(&mut ui, "Track spectrum");

    ui.query_all_by_label("Collapse EQ").next().unwrap().click();
    ui.run();
    assert_eq!(handle.watched_eq(), watch("i2"));
    execute(&handle, "track insert remove", &["t1", "i2"]);
    ui.run();
    assert_eq!(handle.watched_eq(), None);
    ui.get_by_label("Expand EQ").click();
    ui.run();
    assert_eq!(handle.watched_eq(), watch("i1"));
    ui.get_by_label_contains("t2 Bass").click();
    ui.run();
    assert_eq!(handle.watched_eq(), None);
    ui.get_by_label_contains("t1 Lead").click();
    ui.run();
    assert_eq!(handle.watched_eq(), watch("i1"));
    ui.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    ui.run();
    assert_eq!(handle.watched_eq(), None);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    ui.run();
    assert_eq!(handle.watched_eq(), watch("i1"));
    press(&mut ui, Key::I);
    assert_eq!(handle.watched_eq(), None);
    handle.shutdown_and_wait();
}

fn wait_for_spectrum(ui: &mut Harness<'_>, label: &str) {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        ui.step();
        if (label != "Track spectrum" || ui.query_by_label("Live EQ spectrum").is_none())
            && ui.query_all_by_label(label).any(|node| {
                node.value()
                    .is_some_and(|v| v.starts_with("31 bands; strongest:"))
            })
        {
            return;
        }
        assert!(Instant::now() < deadline, "expected audible {label}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn assert_reduction(ui: &Harness<'_>, label: &str, reduction: f32) {
    let meter = ui.get_by_label(label);
    assert_eq!(
        meter.value().as_deref(),
        Some(format!("{reduction:.1} dB").as_str())
    );
    let well = meter.rect();
    assert!(
        ui.output().shapes.iter().any(|shape| {
            let Shape::Rect(shape) = &shape.shape else {
                return false;
            };
            (shape.rect.top() - well.top()).abs() < 0.1
                && shape.rect.x_range() == well.x_range()
                && shape.rect.height() > 1.0
                && shape.rect.height() < well.height()
        }),
        "expected a part-height reduction fill starting at the top of {label}"
    );
}
