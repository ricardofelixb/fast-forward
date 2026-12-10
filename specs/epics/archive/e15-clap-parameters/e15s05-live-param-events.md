# e15s05: Set a parameter through the running instance

## Requirements
MODIFIED: **Before:** after e15s04, a live `plugin param set` computes bytes on a headless instance and loads them into the playing instance. **After:** when the session hosts the track's instance, the set goes to that instance directly, and its state is then captured:

- Text values are converted with the live instance's `text_to_value` on the owner thread.
- When the instance is active, the owner pushes `(param id, value)` into a single-producer queue (`rtrb`, capacity 64, allocated when the instrument is prepared, one per instance). `OfflineInstrument::block` (`crates/ff-clap/src/offline.rs`) drains it into `CLAP_EVENT_PARAM_VALUE` events at offset 0, ahead of note events at offset 0, and counts each drained value through `Signals`. The owner waits up to 250 ms for the count, the same bound as `StateHandle::snapshot`.
- When the instance is not active (before activation, or while the owner restarts it at the plugin's request), the owner applies the value with `params.flush` on the inactive main-thread handle. The live processor runs every audio block whether or not the transport is playing, so a set while stopped takes the queue path.
- Then the session captures the instance's state and commits those bytes as the new revision, marked as already applied in `live.rs`, so e15s04 does not reload it. Undo and redo still load revisions as in e15s04.
- If the queue is full or the audio thread does not drain it within 250 ms, the set falls back to the e15s04 headless path. Its state load gives the same result whether or not the queued value arrives later.
- `EventBuffer` capacity becomes `live_capacity` plus the queue capacity, so draining never allocates. `process_live` still refuses more note edges than `live_capacity`.
- Fixture: `process` accepts `CLAP_EVENT_PARAM_VALUE` events instead of failing on non-note events, and applies Level and Gain from the event's sample offset.

Reason for Depth: the queue is the only way to change a processing plugin without a state reload; CLAP allows `flush` on the main thread only while the plugin is inactive, and param values for an active plugin must come through `process` or the audio-thread `flush`.

[OK] `rtrb` 0.4 is already an ff-clap dependency.

Impact: `crates/ff-clap/src/offline.rs` (`block`, `process_live` guard at 240–245, `EventBuffer` capacity at 101–120); `crates/ff-clap/src/host.rs` `Signals`; `owner.rs`; fixture `gate.rs` and `events.rs`; `crates/ff-engine/src/live.rs` applied-revision bookkeeping and `session.rs` set path. Tests: `crates/ff-clap/tests/params.rs`, `host_events.rs`; `crates/ff-engine/tests/plugin_params.rs`, `realtime.rs`. Test gap: no test sends a parameter event through `process` or asserts the audio path stays allocation-free with one. About 380 authored lines.

Accepted limits: A set while playing lands at the start of the next block rather than at a musical position. The state captured right after a set can also include values that the plugin changed itself during that block.

## 17. Acceptance
- `crates/ff-clap/tests/params.rs`: a queued Level value changes output from the start of the next live block; an inactive instance takes the value through main-thread `flush`; a full queue reports the fallback condition without blocking.
- `crates/ff-clap/tests/host_events.rs`: parameter events sort before notes at the same offset and the fixture no longer fails on them.
- `crates/ff-engine/tests/plugin_params.rs`: while a held fixture note plays, `plugin param set` Level 0.25 lowers the meter level without restarting the note and without a state load; undo still restores Level 1 through a load; a simulated stalled audio thread falls back to the headless path and still sets the value.
- `crates/ff-engine/tests/realtime.rs`: draining parameter values allocates nothing on the audio thread.
