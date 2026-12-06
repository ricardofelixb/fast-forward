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
    fs::write(&path, "31\n").unwrap();
    assert_eq!(read_buffer(&path), None);
    fs::write(&path, "not a number\n").unwrap();
    assert_eq!(read_buffer(&path), None);
}

#[test]
fn reopen_preserves_playback_on_refusal_and_hands_it_over_on_success() {
    struct Stream(Arc<Mutex<Option<OutputCallback>>>);
    impl Drop for Stream {
        fn drop(&mut self) {
            self.0.lock().expect("fake callback lock").take();
        }
    }

    let (engine, mut input) = LiveEngine::new(&Project::new("test"), 48_000, Arc::default());
    let callback = Arc::new(Mutex::new(None));
    let replacement = Arc::new(Mutex::new(None));
    let host_callback = Arc::clone(&callback);
    let host_replacement = Arc::clone(&replacement);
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
            let (slot, frames) = match size {
                cpal::BufferSize::Fixed(256) => (&host_callback, 256),
                // This host accepts the request as a hint but grants a different size.
                cpal::BufferSize::Fixed(64) => (&host_replacement, 128),
                _ => anyhow::bail!("unsupported quantum"),
            };
            process.process(&mut vec![0.0; frames * 2]);
            *slot.lock().unwrap() = Some(process);
            Ok(Box::new(Stream(Arc::clone(slot))))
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

    let mut saved = false;
    output
        .reopen(64, || {
            assert!(callback.lock().unwrap().is_some());
            saved = true;
            Ok(())
        })
        .unwrap();
    assert!(saved);
    assert!(callback.lock().unwrap().is_none());
    assert_eq!(output.status().buffer, Some(128));
    replacement
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .process(&mut [0.0; 256]);
    assert!(input.status().playing);
    assert!(input.status().position > after.position);
}
