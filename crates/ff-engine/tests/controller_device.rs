//! Write HID reports to a real Komplete Kontrol keyboard, then restore it.
#![forbid(unsafe_code)]

use std::{fs::File, io, path::Path};

use ff_engine::controller::Device;
use ff_kontrol::{
    Button, Leds, Level,
    discovery::{Access, access, find},
    host_mode, midi_mode,
    models::Model,
    report, screen,
};

#[test]
#[ignore = "requires a Komplete Kontrol keyboard"]
fn writes_host_reports_and_restores_midi_mode() {
    let found = find(Path::new("/sys"), Path::new("/dev"));
    assert!(
        !found.is_empty(),
        "No Komplete Kontrol keyboard found. Run `fast-forward controller status`."
    );
    let keyboard = found
        .iter()
        .find(|keyboard| access(&keyboard.node) == Access::Ok)
        .expect("No accessible Komplete Kontrol keyboard. Run `fast-forward controller status`.");
    let mut device = File::options()
        .read(true)
        .write(true)
        .open(&keyboard.node)
        .expect("Could not open the keyboard. Run `fast-forward controller status`.");
    device
        .try_lock()
        .expect("Close the Fast Forward session before running the keyboard smoke test.");

    let mut bright = Leds::default();
    for button in [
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
    ] {
        bright.set(button, Level::Bright);
    }
    let model = keyboard.model;
    let host = device
        .write_report(&host_mode())
        .and_then(|()| device.write_report(&report(model, &bright)))
        .and_then(|()| write_frame(&mut device, model, &screen::message(&["Fast Forward"])));

    // Try every part of the restore even if a host or restore report failed.
    let midi = device.write_report(&midi_mode());
    let dark = device.write_report(&report(model, &Leds::default()));
    let blank = write_frame(&mut device, model, &screen::Frame::default());
    host.expect("Could not send host mode, bright LEDs or the test frame.");
    midi.expect("Could not restore MIDI mode.");
    dark.expect("Could not turn the LEDs off.");
    blank.expect("Could not clear the display.");
}

fn write_frame(device: &mut File, model: Model, frame: &screen::Frame) -> io::Result<()> {
    let mut result = Ok(());
    for packet in screen::reports(model, frame) {
        let write = device.write_report(&packet);
        result = result.and(write);
    }
    result
}
