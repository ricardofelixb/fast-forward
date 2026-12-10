//! Komplete Kontrol routing reports.

/// Route knob turns to HID and leave strips and the pedal on MIDI.
pub const fn host_mode() -> [u8; 3] {
    [0xa0, 0x03, 0x04]
}

/// Restore MIDI routing for the knobs, strips and pedal.
pub const fn midi_mode() -> [u8; 3] {
    [0xa0, 0x07, 0x00]
}
