use super::{guidance, pingpong, schedule};

#[test]
fn optimized_medium_schedule_matches_reference() {
    let expected = [
        1.0,
        0.921_225_3,
        0.833_663_3,
        0.735_756_6,
        0.625_557_06,
        0.500_594_4,
        0.357_688_9,
        0.192_677_25,
        0.0,
    ];
    for (actual, expected) in schedule(334).into_iter().zip(expected) {
        assert!((actual - expected).abs() < 1e-6);
    }
}

#[test]
fn pingpong_denoises_then_renoises_except_at_the_endpoint() {
    let mut x = [2.0, -2.0];
    pingpong(&mut x, &[4.0, 4.0], 0.25, 0.5, |_| {}, || 4.0);
    assert_eq!(x, [2.5, 0.5]);
    pingpong(
        &mut x,
        &[4.0, 4.0],
        0.5,
        0.0,
        |_| {},
        || panic!("final step uses no noise"),
    );
    assert_eq!(x, [0.5, -1.5]);
}

#[test]
fn guidance_discards_the_component_parallel_to_the_conditioned_denoising() {
    let mut cond = [2.0, 0.0];
    guidance(&mut cond, &[1.0, -1.0], 3.0);
    assert_eq!(cond, [2.0, 2.0]);
}
