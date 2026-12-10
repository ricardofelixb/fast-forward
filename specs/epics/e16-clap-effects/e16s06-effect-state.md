# e16s06: Save, capture and undo live CLAP insert state

## Requirements
MODIFIED: **Before:** the engine's `Plugins { errors, states }` (`crates/ff-engine/src/live.rs:175–177`) is keyed by track ID and tracks only hosted instruments. Save (`crates/ff-engine/src/session.rs:681–685`), `dirty` (457–459), the capture before a detaching edit (598–604, 702–716) and the capture and load on undo and redo (764–780, with e15s04's `Message::Load`) cover instruments only. A live CLAP insert's state is written only when the insert is added (e16s03). **After:**

- `Plugins` is keyed by plugin target: a track ID for an instrument, an insert ID for a CLAP insert. Insert IDs (`i1`) and track IDs (`t1`) never collide. `Plugins::prepare` (686–701), `plugin_state_handle` (1187), `plugins_dirty` (1208) and `capture` (1236–1286) iterate both kinds. e16s05's insert error map becomes the `errors` half of the same registry.
- `save` captures every live CLAP insert into its `InsertEffect::Clap` state before writing, as it does for instruments. `status --json` `dirty` turns true when a live effect's state differs from the saved generation, for example after `fixture_edit_feedback`.
- An edit that removes a CLAP insert, or replaces it through `--plugin` on a new insert, captures the instance first. Undo then restores the insert with the state it had, editor changes included. Moving or bypassing an insert keeps the instance and needs no capture.
- Undo and redo across two state revisions of one insert load the revision's bytes into the live instance through `Message::Load`, as e15s04 does for instruments. A failed load reports `clap_state_load` under the insert ID and keeps the previous sound.
- Offline `-p` saves keep the stored state unchanged, because no instance runs.

Reason for Depth: keying one registry by target, not adding a second registry for effects, keeps one capture, dirty and load path for every hosted plugin, so e16s09's returns and e16s13's parameter sets reuse it.

Dependencies: [OK] e15s04's `Message::Load` and revision capture, e16s05's live slots.

Impact: `crates/ff-engine/src/live.rs` (`Plugins`, `prepare`, `plugin_error` at 1174, `plugin_state_handle`, `plugins_dirty`, `capture`), `crates/ff-engine/src/session.rs` (save, dirty, `detaches` and history paths), `crates/ff-core/src/model.rs` (`capture_clap_state` for inserts). Tests that depend on it: `crates/ff-engine/tests/plugin_state.rs` (instrument capture must stay unchanged), `crates/ff-engine/tests/session.rs`, `crates/ff-engine/tests/live_effects.rs`, `crates/ff-engine/tests/plugin_params.rs` (from e15s04). Test gap: nothing captures a non-instrument instance, and no test removes and restores a live hosted instance with changed state. About 360 authored lines.

Accepted limits: Editor changes are captured on save, before a detaching edit, and on undo or redo, not continuously, as for instruments. A crash loses the changes made since the last capture.

## 17. Acceptance
- `crates/ff-engine/tests/live_effects.rs`, in a simulated-output session:
  - After `fixture_edit_feedback` sets Feedback to 0.8, `status` shows `dirty` true. Save writes the state, and reopening plays echoes with feedback 0.8, sample-identical to a render of the saved file.
  - Removing the insert and undoing restores Feedback 0.8 with a new instance. Redo removes it again.
  - A batch that removes two CLAP inserts is one undo step and restores both states.
  - A failing load (`FIXTURE_FAIL_LOAD`) on undo reports `clap_state_load` under the insert ID.
- `crates/ff-engine/tests/plugin_state.rs` and `crates/ff-engine/tests/session.rs` pass unchanged.
