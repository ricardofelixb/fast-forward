# e16s14: List and load CLAP effect presets with the e15 commands

## Requirements
MODIFIED: **Before:** e15s06 and e15s07 add `plugin preset list <track>` and `plugin preset load <track> <preset>` for a track's CLAP instrument. The process-wide index (`crates/ff-clap/src/presets.rs`) crawls a plugin's `clap.preset-discovery-factory`. A load resolves the preset through the index and applies it with `clap.preset-load` as a new state revision. A plugin without the factory lists `supported: false`, and loads fail with `presets_unsupported`. **After:**

- Both commands take a plugin target (e16s10), with the JSON argument `target` and the alias `track`. Replies gain `"target"` and use `"track"` or `"return"` as in e16s13. For an effect target, the index and the load use the effect's descriptor. A load installs the preset's state as a new revision of the effect's `ClapSound` (e16s03). In a live session it captures the effect first and loads the new revision into it (e16s06 and e16s09). Undo, redo, dirty and save work as for instruments.
- The fixture's preset provider also declares container presets for `ff.effect`: `Short` (Feedback 0.2) and `Long` (Feedback 0.85). Its `.ffpreset` file type applies to the effect too. `ff.effect` implements `clap.preset-load` like the fixture synth.

Reason for Depth: the e15 index and load are keyed by plugin ID and state revision, so an effect target needs only the target lookup and the right `ClapSound`. Plugins without a discovery factory, such as Outer Space 2, get presets from a registered folder in e16s15.

Dependencies: [OK] e15s06 and e15s07 (index and load), e16s13 (targets in plugin commands).

Impact: `crates/ff-core/src/registry.rs` (`PluginPresetList` and `PluginPresetLoad` targets), `crates/ff-engine/src/sound_library.rs` (preset resolution for targets), `crates/ff-engine/src/session.rs` (capture selection), the fixture preset provider and `fixture/echo.rs`, `crates/ff-cli/src/output.rs`, snapshots, skill. Tests that depend on it: `crates/ff-clap/tests/presets.rs`, `crates/ff-cli/tests/plugin_presets.rs`, `crates/ff-engine/tests/plugin_params.rs`. Test gap: no test loads a preset into an effect. About 280 authored lines.

Accepted limits: A plugin without a discovery factory has no effect presets until a folder is registered for it in e16s15. The UI has no effect preset picker. Effect presets load through the CLI or the plugin's own editor.

## 17. Acceptance
- `crates/ff-clap/tests/presets.rs`:
  - The fixture index lists `Short` and `Long` for `ff.effect`.
  - Loading `Long` into a headless `ff.effect` gives Feedback 0.85.
  - A `.ffpreset` file from the fixture presets folder loads into `ff.effect`.
- `crates/ff-cli/tests/plugin_presets.rs`, with `-p`:
  - `plugin preset list i1 --json` on an `ff.effect` insert returns `Short` and `Long` with `target` and `track`.
  - `plugin preset load i1 long` lengthens the tail that `measure --track t1` reports. Undo restores it.
  - An unknown name gives `unknown_preset`.
  - Instrument preset commands are unchanged.
- `crates/ff-engine/tests/plugin_params.rs`: in a simulated-output session, `plugin preset load` on a return effect changes the live echo, and undo restores an editor change made before the load.
- The commands snapshot is reviewed. commands.md and sound-and-mix.md describe effect targets, and the skill tests pass.
