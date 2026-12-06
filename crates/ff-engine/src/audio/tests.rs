use super::*;
use crate::live::TransportCommand;

#[test]
fn machine_buffer_round_trips_and_ignores_invalid_values() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fast-forward/output-buffer");
    assert_eq!(read_buffer(&path), None);
    write_buffer(&path, 32).unwrap();
    assert_eq!(read_buffer(&path), Some(32));
    write_buffer(&path, 512).unwrap();
    assert_eq!(read_buffer(&path), Some(512));
    std::fs::write(&path, "31\n").unwrap();
    assert_eq!(read_buffer(&path), None);
    std::fs::write(&path, "not a number\n").unwrap();
    assert_eq!(read_buffer(&path), None);
}

#[test]
fn refused_reopen_leaves_the_previous_stream_playing() {
    let (engine, mut input) = LiveEngine::new(&Project::new("test"), 48_000, Arc::default());
    let callback = Arc::new(Mutex::new(None));
    let host_callback = Arc::clone(&callback);
    let mut output = DeviceOutput::start(
        AudioStatus {
            host: "fake".into(),
            device: "interface".into(),
            rate: 48_000,
            buffer: None,
            errors: 0,
        },
        engine,
        256,
        move |size, mut process| {
            anyhow::ensure!(size == cpal::BufferSize::Fixed(256), "unsupported quantum");
            process.process(&mut [0.0; 512]);
            *host_callback.lock().unwrap() = Some(process);
            struct Stream(Arc<Mutex<Option<OutputCallback>>>);
            impl Drop for Stream {
                fn drop(&mut self) {
                    self.0.lock().expect("fake callback lock").take();
                }
            }
            Ok(Box::new(Stream(Arc::clone(&host_callback))))
        },
    )
    .unwrap();
    input.transport(TransportCommand::Play);
    let tick = || {
        callback
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .process(&mut [0.0; 512]);
        input.status()
    };
    tick();
    let before = tick();
    let error = output.reopen(32, || panic!("refused buffer must not be saved"));
    assert_eq!(error.unwrap_err().to_string(), "unsupported quantum");
    assert_eq!(output.status().buffer, Some(256));
    let after = tick();
    assert!(after.playing);
    assert!(after.position > before.position);
}
