# e17s11: PRESET buttons step through sounds

## Requirements
ADDED: **After:** PRESET Up loads the next and PRESET Down the previous sound for the selected track: a CLAP preset (e15s06, e15s07) on a plugin track, a library patch or kit otherwise.

- Built-in sounds: the selected track's sound steps through the catalog entries of the same kind (patches, or kits), in catalog order (factory first, then project entries in creation order, crates/ff-core/src/catalog.rs:432–434), wrapping at both ends, with `TrackPatch { track, patch: <reference> }`. Each press is one undo step.
- CLAP presets: `PluginPresetList { track, find: None, no_wait: true }` gives the presets sorted by category then name. While `complete` is false the screen shows `Indexing presets…` and the press does nothing; a later press asks again. `supported: false` or an empty list shows `No presets`.
- The song stores no preset name (e15s07), so the controller remembers the last preset `ref` it loaded per track for the session. From there Up loads the next and Down the previous preset, wrapping; with no remembered ref Up loads the first and Down the last.
- A load sends `PluginPresetLoad { track, preset: <ref> }` on the controller worker thread (e17s10), one undo step per load. Presses during a load move the target, and only the latest target is loaded next. The screen shows the preset's name and category from the reply for one second, then the knob page, refreshed for the new state.
- Errors (`presets_unsupported`, `preset_load_failed`, …) show as a one-second message. Both PRESET LEDs are dim when the track has a sound to step through and off otherwise.

Reason for Depth: remembering the ref in the controller avoids storing preset names in the song, which e15s07 deliberately does not do.

Impact: new `crates/ff-engine/src/controller/presets.rs`, `controller/bindings.rs`, the worker from e17s10. Depends on e15s06 and e15s07; does not change them. Dependents: none outside the controller. Test gap: e15 tests load one preset at a time; none step through a list or load from a non-CLI client.

Accepted limits: After a restart, or after a preset loaded from the window or the CLI, the keyboard starts again from the first or last preset. Presets are stepped across all categories, not within the current one. Kits step only through kits and patches only through patches.

## 17. Acceptance
- New `crates/ff-engine/tests/controller_presets.rs`: on a patch track at `factory:init`, PRESET Up assigns the next factory patch and Down returns to `factory:init`; Down from the first patch wraps to the last catalog patch; a kit track steps through kits only; each press is one undo step. On a test-synth fixture track (support/plugin.rs) in a session with simulated output: Up loads the fixture's two container presets (`Quiet`, Level 0.25, and `Loud`, Level 1) in the order `plugin preset list` returns them, and `plugin param get` shows each Level; Down then goes back to the first; a plugin without presets shows the `No presets` frame.
