# e15s04: Keep the live instance in step with state revisions

## Requirements
MODIFIED: **Before:** the live engine replaces a hosted instance only when a track's assignment changes (`Project::keeps_clap_source`, `crates/ff-dsp/src/mixer.rs` `instrument_changes`), and `Session::history` (`crates/ff-engine/src/session.rs` 764–812) captures and prepares only tracks whose assignment changes. e15s03 refuses `plugin param set` while a live instance is hosted. **After:**

- Before preparing a `plugin param set` for a track with a live instance, the session captures that instance's state into the current revision (extend the selection made by `detaches` at `session.rs:1023` for edits and batches), so editor changes made before the set survive both the set and its undo. Remove the `plugin_param_live` refusal.
- `crates/ff-engine/src/live.rs` records the revision each hosted instance holds. When a sent project keeps a track's assignment but carries a different revision, the engine loads that revision's bytes into the existing live instance through a new owner message (`Message::Load(token, bytes, reply)` in `crates/ff-clap/src/owner.rs`, `state.load` on the main thread; the CLAP state extension allows this while the plugin is active). No mixer `Change` and no new instance are needed. A failed load reports `clap_state_load` and leaves the instance and the document's previous revision as they were.
- `history()` treats a revision change like an assignment change for capture: it captures the outgoing instance into its own revision (through `preserve_captures`) before switching, so redo after undo returns any editor changes made after the set.
- Dirty tracking stays correct: the saved-generation bookkeeping in `Plugins.states` is updated after a load, so loading a revision during undo does not by itself count as an unsaved editor change.

Impact: `crates/ff-engine/src/live.rs` (`Plugins`, `plugin_state_handle`, `capture_plugins`, `acknowledge_plugins`, 1029–1041); `crates/ff-engine/src/session.rs` edit, batch and history paths and `detaches`; `crates/ff-clap/src/owner.rs` and `state.rs`; `crates/ff-dsp/src/mixer.rs:1235` keeps its early return. Tests: `crates/ff-engine/tests/plugin_state.rs`, `session.rs`, `realtime.rs`. Test gap (impact map finding a): undo or redo across two byte states under one assignment does not reload the live instance today. About 330 authored lines.

Accepted limits: Loading state into a playing instance follows the plugin's own behaviour and may cut or click held notes; e15s05 avoids the load for live sets but undo and redo still load. A load stalls the owner thread, and so an open editor's timers, for as long as the plugin takes.

## 17. Acceptance
In the new `crates/ff-engine/tests/plugin_params.rs` with a simulated-output session hosting the fixture:
- Editor Gain change through `fixture_edit_gain`, then `plugin param set` Level 0.25: the live instance reports both through `plugin param get`; the next render matches.
- Undo: Level returns to 1 in the live instance and the Gain change remains; redo: Level 0.25 and Gain remain. A Gain change made after the set survives undo followed by redo.
- A batch of two sets is one undo step and one load.
- `status --json` dirty is true after the set, false after save, and true again after undo.
- A failing load (fixture `FIXTURE_FAIL_LOAD` switch, added like `FIXTURE_FAIL_SAVE`) returns `clap_state_load` and keeps playing the previous sound.
- `plugin_state.rs`, `session.rs` and `realtime.rs` pass; the realtime test proves the load causes no allocation on the audio thread.
