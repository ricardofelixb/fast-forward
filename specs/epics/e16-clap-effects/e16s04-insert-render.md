# e16s04: Render and measure CLAP inserts offline, with tails

## Requirements
MODIFIED: **Before:** insert chains process one frame at a time (`InsertChain::process`, `crates/ff-dsp/src/inserts.rs:184–216`), and a CLAP insert passes through as `Processor::Unavailable` (e16s03). `Render::prepare_instruments` (`crates/ff-dsp/src/render.rs`) prepares only hosted instruments. Render stops after 0.1 s of quiet once no track or return is `pending` (`crates/ff-dsp/src/render.rs:386–418`). **After:**

- New `crates/ff-dsp/src/clap_effect.rs` holds `ClapSlot`, which wraps an `OfflineEffect` (e16s02) and a preallocated 64-frame (`BLOCK_FRAMES`) input and output buffer. Each frame writes the input into the block buffer and returns the matching frame of the previous block's output. When the buffer is full, the slot processes the block with the `BlockTime` of the block's first frame. The slot therefore delays its output by exactly 64 frames plus the plugin's own latency. Because the delay is driven by frames, it does not depend on render or device chunk sizes, so e16s05's live output matches this offline output. e16s08 reuses the slot for returns.
- `Processor::Clap(ClapSlot)` joins the insert processors. A bypassed CLAP insert passes audio straight through, without the 64-frame delay, and is not processed.
- `Render::prepare_instruments` is renamed `prepare_plugins` and also prepares every CLAP insert on participating tracks, offline and with restored state. Its callers change: `crates/ff-engine/src/query.rs:499`, `crates/ff-engine/src/query_wav.rs:63`, and the tests in `crates/ff-engine/tests/plugin_render.rs` (155, 163, 278, 421). A missing or refused plugin fails the render with `clap_unavailable`, naming the track, the insert ID and the descriptor. The native-only `render()` and `read()` document that they panic on any CLAP effect, as they do for instruments.
- `TrackMixer` counts as `pending` while a CLAP insert rings (the e16s02 flag) or still holds buffered non-silent output. An automatic-tail export or measure therefore runs past the last note until the echoes decay, capped by the existing 30 s limit. A fixed `--tail` still renders exactly that long.
- Transport for each block comes from the render clock: playing, tempo, and the beat at the block's first frame. The e15s09 `ParamEdge`s are an empty slice until e16s16.
- No latency compensation: the insert's output, and every send after it, is late by 64 frames plus the plugin latency relative to other tracks. The master limiter's lookahead handling (`crates/ff-dsp/src/render.rs:234, 325–329`) is unchanged.

Reason for Depth: `ClapSlot` is the single place that turns the per-frame mixer into CLAP blocks. Inserts and returns share it, so the latency and live-offline identity are decided once.

Rejected design: processing each live or render chunk in stages (sources, then chains, then strips, then returns) would remove the 64-frame delay. It would also restructure the mixer's hot loop, used by `next_live_frame` (`crates/ff-dsp/src/lib.rs:225`), the render and the engine, and it would make CLAP block sizes depend on device buffers and loop points.

Dependencies: [OK] `ff_clap::OfflineEffect` from e16s02.

Impact: `crates/ff-dsp/src/inserts.rs` (`Processor`, `compile`, `process`), new `crates/ff-dsp/src/clap_effect.rs`, `crates/ff-dsp/src/render.rs` (`prepare_plugins`, the pending check), the `TrackMixer` pending check in `crates/ff-dsp/src/lib.rs`, `crates/ff-engine/src/query.rs:499`, `crates/ff-engine/src/query_wav.rs:63`. Tests that depend on it: `crates/ff-dsp/tests/track_inserts.rs` (native chains must be unchanged), `crates/ff-engine/tests/plugin_render.rs`, `crates/ff-cli/tests/measure.rs`. Test gap: no test renders a hosted effect or checks a hosted tail. About 400 authored lines.

Accepted limits: Each CLAP effect adds 64 frames (1.3 ms at 48 kHz) of latency plus the plugin's own, with no compensation. Toggling bypass switches between the delayed and undelayed signal and cuts the plugin's tail. Infinite-tail effects follow e16s02's 2-second quiet rule in automatic-tail renders.

## 17. Acceptance
- New `crates/ff-engine/tests/effect_render.rs`, using the fixture:
  - A track with notes and an `ff.effect` insert renders echoes at rate/10 + 64 frames after each onset, and the export runs past the last note until the echoes fall below -90 dBFS.
  - The same song with the insert bypassed is sample-identical to the song without it.
  - `ff.effect.latency` output starts 96 frames late.
  - `ff.effect.endless` renders end 2 s after its output goes quiet, plus the existing 0.1 s.
  - A missing descriptor fails with `clap_unavailable`, naming the insert.
  - `--tail 1` renders exactly one second.
  - `measure --track t1` agrees with the rendered samples.
- `crates/ff-cli/tests/inserts.rs`: `-p` `render` and `measure --track t1` with an `ff.effect` insert report a longer duration and a different level than the dry track.
- `crates/ff-dsp/tests/track_inserts.rs` and `crates/ff-engine/tests/plugin_render.rs` pass after the rename.
