# e15s07: Load a preset onto a track

## Requirements
ADDED: **After:** `plugin preset load <track> <preset>` is an Edit command. `<preset>` is a `ref` from `plugin preset list`, or a case-insensitive preset name. A name that matches several presets fails with `preset_not_unique` and lists their refs. A name that matches none fails with `unknown_preset`. A plugin without discovery or without `clap.preset-load` fails with `presets_unsupported`. The reply is `{"track", "plugin", "preset": {"name", "ref", "category", "collection"}}`.

- `ff_clap::edit_state` gains `Edit::Preset { location, load_key }`. On the headless instance it calls `PluginPresetLoad::load_from_location` (clack tries `clap.preset-load/2` before the compat ID) with a FILE location path or the PLUGIN location, then `state.save`. The host registers `HostPresetLoad`; its `on_error` message is returned as `preset_load_failed`. A `true` return from `from_location` counts as success; the `loaded` callback is only recorded.
- `sound_library::prepare` resolves the preset through the e15s06 index (waiting for it) and fills the same prepared state field as `plugin param set`. Applying it installs the bytes under a new revision (e15s03). In a live session the instance is captured first and the new revision is loaded into it (e15s04).
- The song does not record a preset name; the sound lives in the state blob, so moving or deleting the preset file later does not change the song.
- Skill: `@ plugin preset load` in commands.md; sound-and-mix.md shows list → load → undo.

Impact: `crates/ff-clap/src/host.rs` (register `HostPresetLoad`), `owner.rs`, `presets.rs`; fixture preset-load for `.ffpreset` files and the two PLUGIN presets; `crates/ff-engine/src/sound_library.rs`, `session.rs` capture selection (shared with `plugin param set`); `registry.rs`; output; snapshot; skill. Test gap: the host never registered a preset-load callback, and no state revision has come from a preset. About 300 authored lines.

Accepted limits: The loaded preset's name is not shown after reopening a song. Plugins that load presets asynchronously and only report through `loaded` later are saved as they stand when `from_location` returns. Each load instantiates the plugin headlessly.

## 17. Acceptance
- `crates/ff-clap/tests/presets.rs`: loading the PLUGIN preset `Quiet` and a `.ffpreset` file each yields bytes whose `describe_state` shows the preset's Level; a broken file returns `preset_load_failed` with the fixture's message.
- `crates/ff-engine/tests/plugin_params.rs`: in a hosted session, `plugin preset load t1 quiet` lowers the live level; undo restores the earlier state, including an editor Gain change made before the load; save and reopen keep the preset's sound.
- `crates/ff-cli/tests/plugin_presets.rs`: `-p` load by ref and by name, then `render` and `measure`; `preset_not_unique` (two fixture files share a name), `unknown_preset`, and `presets_unsupported` for a fixture descriptor without discovery.
- Commands snapshot reviewed; skill tests pass.
