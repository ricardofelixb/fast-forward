//! Exercise the effects in the fixture catalog and through the CLAP process ABI.
#![forbid(unsafe_code)]
#![cfg(feature = "test-synth")]

use ff_clap::{
    BLOCK_FRAMES, BlockTime, ClapError, Edit, OfflineEffect, ParamEdge, ParamValue, describe_state,
    edit_state, fixture_edit_feedback, prepare_effect, prepare_instrument, prepare_live_effect,
};

#[path = "support/fixture.rs"]
mod fixture;

#[test]
fn live_fixture_advertises_effect_variants() {
    if !fixture::in_fixture(
        "live_fixture_advertises_effect_variants",
        "fixture-live.clap",
    ) {
        return;
    }
    let plugins = ff_clap::installed_plugins().unwrap();
    let effects: Vec<_> = plugins
        .iter()
        .filter(|plugin| plugin.is_effect())
        .map(|plugin| plugin.id.as_str())
        .collect();
    assert_eq!(
        effects,
        [
            "ff.effect",
            "ff.effect.endless",
            "ff.effect.gui",
            "ff.effect.latency",
            "ff.effect.mono"
        ]
    );
}

#[expect(
    clippy::cast_precision_loss,
    reason = "test renders use small frame counts"
)]
fn time(frame: usize, rate: u32) -> BlockTime {
    BlockTime {
        frame,
        beat: frame as f64 * 2.0 / f64::from(rate),
        tempo: 120.0,
        playing: true,
    }
}

fn impulse(effect: &mut OfflineEffect, rate: u32, len: usize) -> Vec<[f32; 2]> {
    let mut audio = vec![[0.0; 2]; len];
    audio[0] = [1.0, -0.5];
    for (block, input) in audio.chunks_mut(BLOCK_FRAMES).enumerate() {
        effect
            .process(input, &[], time(block * BLOCK_FRAMES, rate))
            .expect("valid impulse block");
        for (i, frame) in input.iter_mut().enumerate() {
            *frame = effect.sample(i);
        }
    }
    audio
}

fn close(actual: [f32; 2], gain: f32) {
    assert!(
        (actual[0] - gain).abs() < 1e-6,
        "left: {actual:?}, expected gain: {gain}"
    );
    assert!(
        (actual[1] + gain / 2.0).abs() < 1e-6,
        "right: {actual:?}, expected gain: {gain}"
    );
}

#[test]
fn impulse_echoes_in_stereo_at_each_rate() {
    if !fixture::in_fixture("impulse_echoes_in_stereo_at_each_rate", "fixture.clap") {
        return;
    }
    for rate in [44_100, 48_000, 96_000] {
        let mut effect = prepare_effect("ff.effect", rate, None).unwrap();
        let delay = rate as usize / 10;
        for (frame, output) in impulse(&mut effect, rate, 3 * delay + 1)
            .into_iter()
            .enumerate()
        {
            let expected = match frame {
                0 => 0.5,
                i if i == delay => 0.5,
                i if i == 2 * delay => 0.25,
                i if i == 3 * delay => 0.125,
                _ => 0.0,
            };
            close(output, expected);
        }
    }
}

#[test]
fn live_feedback_edit_round_trips_through_saved_state() {
    if !fixture::in_fixture(
        "live_feedback_edit_round_trips_through_saved_state",
        "fixture.clap",
    ) {
        return;
    }
    let rate = 48_000;
    let mut live = prepare_live_effect("ff.effect", rate, None).unwrap();
    let state = live.state_handle();
    let before = state.generation();
    fixture_edit_feedback(0.8);
    let output = impulse(&mut live, rate, 9_601);
    assert!(state.generation() > before);
    close(output[9_600], 0.4);
    let mut restored = prepare_effect("ff.effect", rate, state.snapshot().unwrap().bytes).unwrap();
    let after = impulse(&mut restored, rate, output.len());
    for (actual, expected) in after
        .into_iter()
        .flatten()
        .zip(output.into_iter().flatten())
    {
        assert_eq!(actual.to_bits(), expected.to_bits());
    }
}

#[test]
fn effect_state_can_be_described_and_edited_without_checking_ports() {
    if !fixture::in_fixture(
        "effect_state_can_be_described_and_edited_without_checking_ports",
        "fixture-live.clap",
    ) {
        return;
    }
    let params = describe_state("ff.effect", None).unwrap();
    let info: Vec<_> = params
        .iter()
        .map(|p| (p.id, p.name.as_str(), p.min, p.max, p.default))
        .collect();
    assert_eq!(
        info,
        [(1, "Feedback", 0.0, 0.9, 0.5), (2, "Mix", 0.0, 1.0, 0.5)]
    );
    let edited = edit_state(
        "ff.effect.mono",
        None,
        Edit::Param {
            id: 2,
            value: ParamValue::Text("0.25".into()),
        },
    )
    .unwrap();
    let params = describe_state("ff.effect.mono", Some(&edited.bytes)).unwrap();
    assert_eq!(params[1].value.to_bits(), 0.25_f64.to_bits());
}

#[test]
fn latency_is_reported_and_delays_the_fixture_output() {
    if !fixture::in_fixture(
        "latency_is_reported_and_delays_the_fixture_output",
        "fixture-live.clap",
    ) {
        return;
    }
    let rate = 48_000;
    let mut delayed = prepare_effect("ff.effect.latency", rate, None).unwrap();
    assert_eq!(delayed.latency(), 32);
    let plain = prepare_effect("ff.effect", rate, None).unwrap();
    assert_eq!(plain.latency(), 0);
    let output = impulse(&mut delayed, rate, 4_833);
    close(output[0], 0.0);
    close(output[31], 0.0);
    close(output[32], 0.5);
    close(output[4_832], 0.5);
}

#[test]
fn role_and_stereo_layout_are_required_for_activation() {
    if !fixture::in_fixture(
        "role_and_stereo_layout_are_required_for_activation",
        "fixture-live.clap",
    ) {
        return;
    }
    assert!(matches!(
        prepare_effect("ff.effect.mono", 48_000, None),
        Err(ClapError::EffectLayout)
    ));
    assert!(
        matches!(prepare_effect("ff.fixture", 48_000, None), Err(ClapError::MissingDescriptor(id)) if id == "ff.fixture")
    );
    assert!(
        matches!(prepare_instrument("ff.effect", 48_000), Err(ClapError::MissingDescriptor(id)) if id == "ff.effect")
    );
}

#[test]
fn ringing_stops_at_the_finite_tail_or_two_seconds_of_quiet_output() {
    if !fixture::in_fixture(
        "ringing_stops_at_the_finite_tail_or_two_seconds_of_quiet_output",
        "fixture-live.clap",
    ) {
        return;
    }
    let rate = 100;
    let mut finite = prepare_effect("ff.effect", rate, None).unwrap();
    let silence = [[0.0; 2]];
    assert!(!finite.process(&silence, &[], time(0, rate)).unwrap());
    let input = [[0.0, 0.0], [0.0, 1.0], [0.000_01, 0.0]];
    assert!(finite.process(&input, &[], time(1, rate)).unwrap());
    let tail_end = 2 + 128 * rate as usize / 10;
    for frame in 4..tail_end {
        assert_eq!(
            finite.process(&silence, &[], time(frame, rate)).unwrap(),
            frame + 1 < tail_end
        );
    }

    let mut endless = prepare_effect("ff.effect.endless", rate, None).unwrap();
    for frame in 0..=2 * rate as usize {
        let sample = if frame == 2 { [0.0, 0.000_1] } else { [0.0; 2] };
        // The dry sample and first echo exceed -90 dBFS. Later echoes do not.
        assert!(endless.process(&[sample], &[], time(frame, rate)).unwrap());
    }
    for frame in 201..=212 {
        assert_eq!(
            endless.process(&silence, &[], time(frame, rate)).unwrap(),
            frame < 212
        );
    }
}

#[test]
fn queued_values_precede_sample_timed_automation() {
    if !fixture::in_fixture(
        "queued_values_precede_sample_timed_automation",
        "fixture.clap",
    ) {
        return;
    }
    let rate = 48_000;
    let mut live = prepare_live_effect("ff.effect", rate, None).unwrap();
    let state = live.state_handle();
    let input = [[1.0, -0.5]; 3];
    let edges = [ParamEdge {
        frame: 2,
        id: 2,
        value: 1.0,
    }];
    for _ in 0..64 {
        assert!(state.queue_param(2, 0.25).unwrap());
    }
    assert!(!state.queue_param(2, 0.1).unwrap());
    live.process(&input, &edges, time(0, rate)).unwrap();
    close(live.sample(0), 0.75);
    close(live.sample(1), 0.75);
    close(live.sample(2), 0.0);
    assert!(state.queue_param(2, 0.25).unwrap());
    let edges = [ParamEdge {
        frame: 3,
        id: 2,
        value: 0.5,
    }];
    live.process(&input, &edges, time(3, rate)).unwrap();
    close(live.sample(0), 0.5);
}
