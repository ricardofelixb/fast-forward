use super::*;

fn send(tap: &mut HistoryTap, frames: usize, sample: f32) {
    let at = Instant::now();
    tap.capture(
        &vec![[sample; 2]; frames],
        0.0,
        120.0,
        Stamp::default(),
        Callback {
            at,
            buffer: frames,
            offset: 0,
            frames,
            transport: Transport::Playing,
        },
    );
    tap.finish(at);
}

#[test]
fn partial_exact_and_overwritten_windows() {
    let (mut tap, mut history) = channel(10);
    assert!(history.window(30.0).is_none());
    for i in 0_u16..31 {
        tap.split(Cause::Loop);
        send(&mut tap, 10, f32::from(i));
        let window = history.window(30.0).unwrap();
        assert_eq!(window.samples.len(), (10 * usize::from(i + 1)).min(300));
        assert_eq!(window.segments.len(), usize::from(i + 1).min(30));
        assert_eq!(
            window.samples[0][0].to_bits(),
            f32::from(i.saturating_sub(29)).to_bits()
        );
        assert_eq!(
            window.samples.last().unwrap()[0].to_bits(),
            f32::from(i).to_bits()
        );
    }
    let latest = history.window(0.5).unwrap();
    assert_eq!(latest.samples, [[30.0; 2]; 5]);
    assert_eq!(latest.segments[0].frames, 5);
    assert!((latest.segments[0].beat - 1.0).abs() < 1e-12);
}

#[test]
fn trailing_drops_are_silence_even_if_play_stops_before_the_next_drain() {
    let (mut tap, mut history) = channel(10);
    send(&mut tap, 10, 1.0);
    send(&mut tap, 7, 2.0);
    let window = history.window(30.0).unwrap();
    assert_eq!(&window.samples[..10], &[[1.0; 2]; 10]);
    assert_eq!(&window.samples[10..], &[[0.0; 2]; 7]);
    assert_eq!(window.segments[1].cause, Some(Cause::Gap));
    assert_eq!(window.segments[1].frames, 7);
    send(&mut tap, 3, 3.0);
    let window = history.window(30.0).unwrap();
    assert_eq!(&window.samples[17..], &[[3.0; 2]; 3]);
    assert_eq!(window.segments[1].frames, 7);
    assert_eq!(window.segments[2].first, 17);
    assert_eq!(window.segments[2].cause, Some(Cause::Gap));
    assert!(window.segments[1].missing);
    assert!(!window.segments[2].missing);
}

#[test]
fn reset_rejects_queued_old_audio_and_only_new_frames_can_fill_history() {
    let (mut tap, mut history) = channel(10);
    send(&mut tap, 5, 1.0);
    history.invalidate();
    assert!(history.window(30.0).is_none());
    tap.reset();
    assert!(history.window(30.0).is_none());
    send(&mut tap, 4, 2.0);
    let window = history.window(30.0).unwrap();
    assert_eq!(window.generation, 1);
    assert_eq!(window.samples, [[2.0; 2]; 4]);
}
