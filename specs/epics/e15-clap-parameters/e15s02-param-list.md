# e15s02: List and read a track plugin's parameters from the CLI

## Requirements
ADDED: **After:** two query commands read the parameters of the CLAP instrument on a note track:

- `plugin param list <track> [--find TEXT] [--automatable]` replies `{"track", "plugin", "params": [...]}`, sorted by parameter ID. Each entry has `id, name, module, min, max, default, value, text, flags` with the `ParamFlags` names from e15s01. Hidden parameters are left out of the list. `--find` keeps entries whose `name` or `module` contains every whitespace-separated term, ignoring case. `--automatable` keeps automatable, writable parameters.
- `plugin param get <track> <param>` replies `{"track", "plugin", "param": {...}}` for one parameter chosen with `find_param` (ID, name or `module/name`). Hidden parameters can be read by ID.
- In a live session that hosts the track's instance, values come from `StateHandle::params` on that instance, so unsaved editor changes are reported. Otherwise (`-p`, `--no-audio`, no audio device) they come from `describe_state` with the track's saved state.
- Errors: `not_plugin_track` for a native or audio track; `clap_unavailable` when the plugin is not installed; `plugin_no_params`; `unknown_param`; `param_not_unique` with the candidate `module/name` list in the error details.
- Text output: one line per parameter with ID, `module/name`, value, text in parentheses, and set flags.
- Skill: add both commands to `crates/ff-cli/skill/references/commands.md` beside `@ plugin list`, and in `crates/ff-cli/skill/references/sound-and-mix.md`, section Installed CLAP instruments, explain how to find a knob by name and that IDs are stable for a plugin.

[OK] No new dependency.

Impact: `crates/ff-core/src/registry.rs` (`commands!`, Query kind, next to `PluginList`/`PluginShow`); the query path that answers `plugin list` (`crates/ff-engine/src/query.rs` ~357) and the session's live handles (`crates/ff-engine/src/live.rs` `plugin_state_handle`); `crates/ff-cli/src/output.rs` text output; `crates/ff-cli/tests/commands.rs` snapshot `commands__commands_json.snap`; `crates/ff-cli/tests/skill.rs` checks commands.md against the registry. Test gap: no plugin query reads a live instance's current value, and no test covers a plugin query on a native track. About 300 authored lines.

Accepted limits: A query without a live instance instantiates the plugin each time. Values are plain CLAP values, not normalised. No per-session parameter cache; the UI adds its own in e15s10.

## 17. Acceptance
In the new `crates/ff-cli/tests/plugin_params.rs` (fixture through `FF_TEST_CLAP_SYSTEM_ROOT`, as in `plugin_track.rs`):
- `-p` on a fixture track: `plugin param list --json` matches the exact JSON for Gain and Level; `--find amp` and `--automatable` return only Level; text output lists both lines.
- `plugin param get` by `1`, `level`, `Amp/Level` returns the same parameter. An unknown name returns `unknown_param`; a native track returns `not_plugin_track`; a track whose plugin is not installed returns `clap_unavailable`.
- In a live session with simulated output, after an editor edit through `ff_clap::fixture_edit_gain` (as in `plugin_song.rs`), `plugin param get` reports the edited Gain before saving.
- `commands --json` snapshot reviewed and updated; `cargo nextest run -p ff-cli --locked -E 'test(skill_)'` passes.
