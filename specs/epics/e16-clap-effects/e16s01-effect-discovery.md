# e16s01: List CLAP effects beside instruments

## Requirements
MODIFIED: **Before:** discovery keeps only descriptors with the `instrument` feature. `Catalog::instruments` (`crates/ff-clap/src/discovery.rs:123`) is the only listing, the owner's `Message::List` replies with it, and `plugin list` returns `{"plugins": [{"id", "name", "vendor"}]}` built from `ff_clap::installed_instruments()` (`crates/ff-engine/src/query.rs:362–367`). Its text output says "No CLAP instruments found." when the list is empty (`crates/ff-cli/src/output.rs:409–418`). **After:**

- `Descriptor` gains `is_effect()`, which is true for the `audio-effect` feature, and `kinds()`. `Catalog` gains `effects()` and `effect(id)`. `ff_clap::installed_plugins()` returns every descriptor that is an instrument, an effect or both. `installed_instruments()` stays and behaves as before.
- `plugin list [--kind instrument|effect]` lists installed instruments and effects, sorted as before. Each row gains `"kinds"`, which is `["instrument"]`, `["effect"]` or `["instrument", "effect"]`. `--kind` keeps only rows with that kind. The text output adds a kinds column. An empty list prints "No CLAP plugins found.", or "No CLAP effects found." or "No CLAP instruments found." when filtered.
- Instrument behaviour does not change. `PluginCatalog` (`crates/ff-ui/src/plugin_catalog.rs:14–28`) asks for `--kind instrument`, so the picker's Plugins category (`crates/ff-ui/src/patch_picker.rs:84–100`) still lists only instruments. `track plugin t1 ff.effect` keeps the `clap_instrument_not_found` error from `prepare_plugin` (`crates/ff-engine/src/sound_library.rs:190`).
- The fixture already advertises `ff.effect` ("Fixture Effect", `audio-effect`, in `crates/ff-clap/src/discovery/fixture.rs:48`). It now appears with `"kinds": ["effect"]`. Its processing comes in e16s02.

Dependencies: [OK] clack-host `features::AUDIO_EFFECT` is already imported by the fixture. No new crates.

Impact: `crates/ff-clap/src/discovery.rs` (`Descriptor`, `Catalog`), `crates/ff-clap/src/owner.rs` (`Message::List`), `crates/ff-clap/src/lib.rs` exports; `crates/ff-core/src/registry.rs:591` (`PluginList` gains `kind`), `crates/ff-engine/src/query.rs:357–367`, `crates/ff-cli/src/output.rs:214–244, 409–418`; `crates/ff-ui/src/plugin_catalog.rs`. Snapshots `crates/ff-cli/tests/snapshots/commands__commands_text.snap:106` and `commands__commands_json.snap:3067`. Skill: `crates/ff-cli/skill/references/commands.md:62–70` and `sound-and-mix.md:14–24` (the instrument-only wording). Tests that depend on it: `crates/ff-clap/tests/discovery.rs` (95), `crates/ff-cli/tests/plugin_list.rs` (39, 59), `crates/ff-cli/tests/plugin_track.rs`, `crates/ff-ui/tests/patch_picker.rs:38`. Test gap: no test lists an effect or proves the picker filters effects out. About 250 authored lines.

Accepted limits: `kinds` reports declared features only. A plugin listed as an effect can still be refused later if its audio ports don't match (e16s02).

## 17. Acceptance
- `crates/ff-clap/tests/discovery.rs`: the fixture root lists `ff.fixture` as an instrument and `ff.effect` as an effect. `Catalog::instrument("ff.effect")` is `None` and `Catalog::effect("ff.effect")` is found.
- `crates/ff-cli/tests/plugin_list.rs`: `plugin list --json` includes both rows with their `kinds`. `--kind effect` returns only `ff.effect`, and `--kind instrument` returns the previous instrument list. The text output shows the kinds column. An empty effect filter prints "No CLAP effects found."
- `crates/ff-cli/tests/plugin_track.rs`: `track plugin t1 ff.effect` fails with `clap_instrument_not_found`.
- `crates/ff-ui/tests/patch_picker.rs`: with the fixture installed, the Plugins category lists no effect.
- The commands snapshot diff is reviewed. commands.md documents `--kind`, sound-and-mix.md says that `plugin list` shows instruments and effects, and the skill tests pass.
