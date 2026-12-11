# e16s05: Hear CLAP inserts live, playing and stopped

## Requirements
MODIFIED: **Before:** `InsertChain::prepare(project, track, old, rate)` (`crates/ff-dsp/src/inserts.rs:59–78`) builds a new chain on the session thread and maps stable insert IDs to the old chain. The audio thread applies `Change::Inserts` and calls `carry_state` (`inserts.rs:82–84, 184`) for each mapped slot. A live CLAP insert is not prepared, so it passes through. **After:**

- On the session thread, `InsertChain::prepare` activates a live `OfflineEffect` with `ff_clap::prepare_live_effect` and the insert's state, for every CLAP insert that has no running instance with the same assignment and revision in the old chain. This follows `PreparedHosted::new` (`crates/ff-dsp/src/mixer.rs`). A CLAP insert that does have one gets an empty placeholder, and on the audio thread `carry_state` moves the running `ClapSlot`, buffers included, into the new chain without allocating. Bypass, move, adding or removing other inserts, and volume or patch edits therefore keep the instance and its tail running. Each live change preparation (`LiveChange` at `crates/ff-dsp/src/mixer.rs:1098–1171`) keeps the e14 rule that a preparation must not block the audio thread.
- Instances left in the replaced chain are retired through `Retired` and disposed off the audio thread (the `OfflineInstrument`-style `Drop` sends `Message::Dispose`).
- Live processing runs whenever the mixer runs, playing or stopped. Transport stop, seek and loop wrap do not reset CLAP effects, so tails keep ringing, as the built-in Delay does. `stop_hosted` (`crates/ff-engine/src/live.rs:316`) touches instruments only. Each block gets the transport of its first frame: playing, tempo, and the beat from the transport clock.
- If activation fails (missing plugin, refused layout), the slot passes audio through. The error is kept per insert ID next to the per-track instrument errors (`Plugins.errors`, `crates/ff-engine/src/live.rs:175`) and reported where `status` reports instrument errors (`crates/ff-engine/src/session.rs:954`), with the insert ID as the key.
- `--no-audio` sessions do not activate effects, as for instruments.

Dependencies: [OK] `prepare_live_effect` from e16s02 and `ClapSlot` from e16s04.

Impact: `crates/ff-dsp/src/inserts.rs` (`prepare`, `carry_state`), `crates/ff-dsp/src/clap_effect.rs` (live constructor), `crates/ff-dsp/src/mixer.rs` (`LiveChange` for `Inserts`, `Retired`), `crates/ff-engine/src/live.rs` (the live loop at 271–306, which is unchanged but exercised, and the error map), `crates/ff-engine/src/session.rs:954`. Tests that depend on it: `crates/ff-engine/tests/live_edits.rs`, `realtime.rs` (allocation asserts), `crates/ff-dsp/tests/track_inserts.rs` (live paths at 210, 339, 431, 482–497). Test gap: no live test runs a hosted effect, and the allocation test has no effect case. About 380 authored lines.

Accepted limits: A failed effect passes audio through live but fails offline renders (e16s04), because a silent wrong export is worse than an error and live editing should keep sounding. Activation of a new CLAP insert takes as long as the plugin needs, and the edit is heard when it finishes.

## 17. Acceptance
- New `crates/ff-engine/tests/live_effects.rs`, using a device-free engine:
  - One uninterrupted pass of a song with an `ff.effect` insert is sample-identical to its offline render.
  - After stop, the echoes keep sounding for their tail.
  - Bypassing, moving, and adding an EQ before the CLAP insert keep the same `StateHandle` (`same_instance`) and do not restart the tail.
  - Removing the insert disposes the instance.
  - A missing descriptor passes audio through and reports the error under `i1`.
- `crates/ff-engine/tests/realtime.rs`: playing, stopping, bypassing and moving a CLAP insert allocates nothing on the audio thread.
- `crates/ff-engine/tests/live_edits.rs` passes unchanged.
