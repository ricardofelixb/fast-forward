# e16s13: Read and set CLAP effect parameters with the e15 commands

## Requirements
MODIFIED: **Before:** e15s02, e15s03 and e15s05 add `plugin param list | get | set <track> …` for a track's CLAP instrument. Their replies start `{"track", "plugin", …}`. Sets compute new state bytes in `crates/ff-engine/src/sound_library.rs` `prepare` (`ff_clap::edit_state`), install them under a new revision, and in a live session go through the instance's parameter queue and are then captured. **After:**

- The three commands take a plugin target (e16s10's `PluginTarget`): a track ID for its instrument, or a CLAP effect ID on a track insert or a return. The JSON argument becomes `target`, with the alias `track`, so e15 callers and batches keep working.
- Replies gain `"target"`. They keep `"track"` for instruments and CLAP inserts (the owning track) and use `"return"` for return effects. Instrument replies are otherwise unchanged.
- `prepare` resolves the target to its `ClapSound`, whether on the track, in `InsertEffect::Clap` or in `ReturnEffect::Clap`, and runs `edit_state` with the effect descriptor. Applying the command installs the bytes under a new revision of that `ClapSound` (e16s03). Undo, redo, `batch`, dirty and save work as for instruments. Offline render and measure restore the bytes, so they hear the set.
- In a live session the set goes to the running effect through its `OfflineEffect` parameter queue (e16s02 shares e15s05's), whether playing or stopped, and the session captures the effect through the e16s06 registry. The fallback to a headless edit and state load works as in e15s05.
- Errors: `not_clap_effect` for a built-in insert or return effect, `unknown_plugin_target`, `clap_unavailable` when the plugin is not installed, and the e15 parameter errors (`unknown_param`, `param_range`, `param_text`, `param_read_only`). `not_plugin_track` stays for a track without a CLAP instrument.
- The `return effect set` error `not_native_effect` (e16s07) now names `plugin param set <id>` in its hint.

Reason for Depth: resolving a target to a `ClapSound` once lets every e15 path (headless edit, live queue, capture and revision) serve effects without a parallel implementation.

Dependencies: [OK] e15s02, e15s03 and e15s05 (commands, revisions, live queue), e16s06 and e16s09 (effect registry), e16s10 (`PluginTarget`).

Impact: `crates/ff-core/src/registry.rs` (the three `PluginParam*` commands), `crates/ff-core/src/model.rs` and `crates/ff-core/src/model/returns.rs` (find and replace a `ClapSound` by target), `crates/ff-engine/src/sound_library.rs` (`prepare` for targets), `crates/ff-engine/src/session.rs` (live set path and capture selection), `crates/ff-engine/src/live.rs` (queue lookup by target), `crates/ff-cli/src/output.rs`, snapshots, skill. Tests that depend on it: `crates/ff-cli/tests/plugin_params.rs`, `crates/ff-cli/tests/plugin_song.rs`, `crates/ff-engine/tests/plugin_params.rs`, `crates/ff-engine/tests/realtime.rs`. Test gap: no test sets a parameter on a plugin that isn't a track's instrument. About 380 authored lines.

Accepted limits: As in e15s05, a set while playing lands at the start of the next 64-frame block, not at a musical position.

## 17. Acceptance
- `crates/ff-cli/tests/plugin_params.rs`, with `-p`:
  - `plugin param list i1 --json` on an `ff.effect` insert lists Feedback and Mix with `target` and `track`, and on `r1`'s effect it shows `return`.
  - `plugin param set i1 feedback 0.8` then `measure --track t1` reports a longer, louder tail than before. Undo restores it.
  - A batch with `{"cmd": "plugin param set", "args": {"track": "t1", …}}` still works for an instrument.
  - `not_clap_effect` and `unknown_plugin_target` are returned.
- `crates/ff-engine/tests/plugin_params.rs`, in a simulated-output session:
  - A set on a playing `ff.effect` insert changes the echo without a state load or restart, and `status` shows `dirty`.
  - Undo loads the previous revision.
  - A set on a return effect while stopped takes effect.
- `crates/ff-engine/tests/realtime.rs`: a live effect set allocates nothing on the audio thread.
- The commands snapshot is reviewed. commands.md describes plugin targets, sound-and-mix.md shows an effect parameter example, and the skill tests pass.
