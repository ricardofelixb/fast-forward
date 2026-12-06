//! The routed reader uses the input clock, not the playback clock.
#![forbid(unsafe_code)]

#[path = "support/input.rs"]
mod fake;

use ff_engine::input::{InputRouteState, InputSpan};

use fake::{FakeInput, command, select};

#[test]
fn attaching_while_off_does_not_open_an_input_and_only_one_reader_can_attach() {
    let (fake, session) = FakeInput::session();
    command(&session, "track add", &["voice"]);
    command(&session, "track input", &["t1", "2"]);
    let mut reader = session.attach_input("t1").unwrap();
    assert!(fake.is_empty());
    assert_eq!(reader.snapshot().unwrap().state, InputRouteState::DeviceOff);
    assert_eq!(reader.try_read(&mut [0.0; 4]), None);
    assert_eq!(session.attach_input("t1").unwrap_err().code, "input_busy");

    select(&session);
    let route = reader.snapshot().unwrap();
    assert_eq!(route.state, InputRouteState::Active);
    assert_eq!(route.track, "t1");
    assert_eq!(route.device_id.as_deref(), Some(fake::ID));
    assert_eq!(route.channel.map(std::num::NonZeroU16::get), Some(2));
    assert_eq!(route.sample_rate_hz, Some(44_100));
    let mut output = [0.0; 4];
    assert_eq!(reader.try_read(&mut output), None);
    fake.samples(0, |input| {
        input.i16(&[i16::MIN, 8192, 0, -16384, 1, 32767, -1])
    });
    assert_eq!(
        reader.try_read(&mut output[..2]),
        Some(InputSpan {
            generation: route.generation,
            first_frame: 0,
            frames: 2,
            discontinuity: true,
        })
    );
    assert_eq!(&output[..2], &[0.25, -0.5]);
    assert_eq!(
        reader.try_read(&mut output),
        Some(InputSpan {
            generation: route.generation,
            first_frame: 2,
            frames: 1,
            discontinuity: false,
        })
    );
    assert_eq!(output[0], f32::from(i16::MAX) / 32768.0);
}
