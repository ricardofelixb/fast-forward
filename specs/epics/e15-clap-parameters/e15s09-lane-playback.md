# e15s09: Play parameter lanes live and in offline render

## Requirements
MODIFIED: **Before:** hosted instruments receive only note events (`crates/ff-dsp/src/instrument/hosted.rs` for render and measure, `crates/ff-dsp/src/mixer/hosted.rs` live), and `param:` lanes from e15s08 are silent. **After:** enabled, resolved parameter lanes reach the plugin as `CLAP_EVENT_PARAM_VALUE` events, the same way offline and live:

- A pure function in `crates/ff-dsp/src/automation.rs` yields the events for a frame range from a lane, the frames-per-beat mapping and a per-lane "last sent" value. It emits at song frames that are multiples of 64 (`BLOCK_FRAMES`) and at each breakpoint's frame, only when the value differs from the last one sent. It clamps to the descriptor range and rounds stepped values. Times come from the song frame, not the block start, so an uninterrupted pass from the same start sends identical events live and offline.
- `OfflineInstrument::process` and `process_live` (`crates/ff-clap/src/offline.rs`) take a slice of `ParamEdge { frame, id, value }` beside the note edges and merge both in time order. Parameter events go before notes at the same frame. The `EventBuffer` reserves a fixed budget of 128 parameter events per block on top of the note capacity (and the e15s05 queue). Events past the budget wait for the next block; this never allocates.
- Offline: `Hosted::prepare` collects the track's lanes, and `refill` passes their edges for each block.
- Live: a new mixer `Change::Params(usize, Option<Arc<[ParamLane]>>)` carries a hosted track's prepared lanes when they change (diffed beside `lane_changed` in `crates/ff-dsp/src/mixer.rs`). The replaced lanes are retired off the audio thread through `Retired`. The mixer `Hosted` keeps preallocated "last sent" slots. They reset on seek, loop wrap, transport start, instrument replacement and revision load (e15s04), so the next block sends current values. While stopped, the value at the playhead is sent once, so the armed instrument sounds as the lane says.
- A lane and a one-off `plugin param set` on the same parameter: the set applies at once and the lane takes over at its next emission.

Impact: `crates/ff-dsp/src/automation.rs`, `instrument/hosted.rs`, `mixer/hosted.rs` (`refill`, `GATES`, `EDGES`), `mixer.rs` (`Change`, diff at ~1150–1230, `Retired`), `render.rs:263`; `crates/ff-clap/src/offline.rs` 197–278; measure and WAV entry points `crates/ff-engine/src/query.rs:499`, `query_wav.rs:63`. Tests: `crates/ff-engine/tests/realtime.rs` (allocation asserts at 20–34, lane and cutoff cases at 604 and 649), `plugin_render.rs`, `plugin_playback.rs`. Test gap: no test compares live and offline plugin output with automation, and the no-allocation test has no hosted-plugin lane case. About 420 authored lines.

Accepted limits: Ramps step every 64 frames (1.3 ms at 48 kHz), not every sample. Live and offline match exactly only for an uninterrupted pass from the same start; after a seek, live sends from the seek point. Values set by lanes can end up in a later state capture. No `CLAP_EVENT_PARAM_MOD`, gesture or per-note events.

## 17. Acceptance
- ff-dsp unit tests: grid and breakpoint emission, change-only sending, stepped rounding, clamping and reset behaviour.
- `crates/ff-clap/tests/params.rs`: parameter edges at nonzero offsets change the fixture's output from that sample; the order with notes at the same frame holds; budget overflow defers events without loss.
- New `crates/ff-engine/tests/plugin_automation.rs`: a fixture track with a Level lane from 0 to 1 over 8 bars. The device-free live render of one uninterrupted pass is sample-identical to the offline render. A seek resends the current value. A lane edit while playing takes effect without restarting notes. Disabling the lane silences its events.
- `crates/ff-engine/tests/realtime.rs`: playing a hosted track with parameter lanes, seeking and replacing lanes allocates nothing on the audio thread.
- `crates/ff-cli/tests/automation_params.rs`: `render` and `measure --track t1` over beats 0–4 report a lower level than over beats 28–32, on disk and in a session.
