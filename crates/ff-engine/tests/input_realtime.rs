//! Capture and the mono worker must reuse storage, even at a gap or on logical detach.
#![forbid(unsafe_code)]

#[path = "support/input.rs"]
mod fake;

use allocation_counter::measure;
use ff_engine::input::InputFailure;

use fake::{FakeInput, command, select};

fn allocation_free(f: impl FnOnce()) {
    let count = measure(f);
    assert_eq!(count.count_total, 0, "allocation on the hot path");
    assert_eq!(count.count_current, 0, "free on the hot path");
}

#[test]
fn producer_and_reader_neither_allocate_nor_free_across_overflow_xrun_and_release() {
    let (fake, session) = FakeInput::session();
    assert!(fake.is_empty());
    command(&session, "track add", &["voice"]);
    command(&session, "track input", &["t1", "2"]);
    select(&session);
    let mut reader = session.attach_input("t1").unwrap();
    let samples = vec![1024; 2 * 8200];
    let mut out = vec![0.0; 8192];

    // Warm the two paths and their caller-owned buffers before counting.
    fake.samples(0, |input| input.i16(&samples[..2]));
    let mut last_callback = reader.try_read(&mut out).unwrap().callback_at;
    for _ in 0..16 {
        fake.samples(0, |input| {
            allocation_free(|| {
                input.i16(&samples); // partial write
                input.i16(&samples[..8]); // full queue
            });
        });
        let generation = reader.snapshot().unwrap().generation;
        allocation_free(|| {
            let span = reader.try_read(&mut out).unwrap();
            assert_eq!(span.frames, 8192);
            assert_eq!(span.callback_frames, 8200);
            assert!(span.callback_at >= last_callback);
            last_callback = span.callback_at;
            assert!(reader.is_current(generation));
            assert!(reader.try_read(&mut out).is_none());
        });
        fake.samples(0, |input| allocation_free(|| input.i16(&samples[..8])));
        allocation_free(|| {
            let span = reader.try_read(&mut out).unwrap();
            assert_eq!(span.frames, 4);
            assert!(span.discontinuity);
        });
        fake.samples(0, |input| allocation_free(|| input.i16(&samples)));
        allocation_free(|| {
            fake.report(0, InputFailure::Xrun);
            assert!(!reader.is_current(generation));
            assert!(reader.try_read(&mut out).is_none()); // stale frames, not actionable audio
        });
    }

    fake.samples(0, |input| input.i16(&samples));
    allocation_free(|| reader.release()); // Logical detach with a full ring.
    fake.samples(0, |input| allocation_free(|| input.i16(&samples)));
    allocation_free(|| assert!(reader.try_read(&mut out).is_none()));
    drop(reader); // Actual resource retirement is a control operation.
}
