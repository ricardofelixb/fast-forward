pub(super) fn tone(midi: u8) -> Vec<f32> {
    let hz = 440.0 * 2.0_f32.powf((f32::from(midi) - 69.0) / 12.0);
    (0..4096_u16)
        .map(|i| 0.3 * (std::f32::consts::TAU * hz * f32::from(i) / 44_100.0).sin())
        .collect()
}
