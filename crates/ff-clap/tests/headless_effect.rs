//! Exercise the effects in the fixture catalog and through the CLAP process ABI.
#![forbid(unsafe_code)]
#![cfg(feature = "test-synth")]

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
            "ff.effect.latency",
            "ff.effect.mono"
        ]
    );
}
