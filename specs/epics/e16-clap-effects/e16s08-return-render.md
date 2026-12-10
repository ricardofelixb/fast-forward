# e16s08: Render and measure CLAP return effects offline, with tails

## Requirements
MODIFIED: **Before:** `ReturnMixer` (`crates/ff-dsp/src/returns.rs:14–75`) runs `Vec<Effect>` of built-in effects frame by frame, and a CLAP return effect passes through (e16s07). `ReturnMixer::pending` (73) requires a nonzero return gain and a ringing built-in effect. `Render::prepare_plugins` (e16s04) prepares instruments and CLAP inserts. **After:**

- `ReturnMixer` keeps an ordered chain of return stages: a built-in `Effect` or a `ClapSlot` from e16s04, the same frame-driven 64-frame slot as inserts. Bypassed stages pass audio through and are not processed.
- `Render::prepare_plugins` also prepares every CLAP return effect, offline with restored state, when the return is fed by at least one participating track. A missing or refused plugin fails the render with `clap_unavailable`, naming the return, the effect ID and the descriptor.
- `ReturnMixer::pending` also counts a ringing or buffered `ClapSlot`, so an automatic-tail export runs until the return's echoes decay, up to the existing 30 s cap.
- `measure --return r1` (`crates/ff-cli/tests/measure.rs:132`) and full renders include the CLAP return. Each block gets transport from the render clock, as for inserts.
- No latency compensation: the return's output is late by 64 frames plus the plugin's latency relative to the dry tracks.

Dependencies: [OK] `ClapSlot` (e16s04) and `ReturnEffect` (e16s07).

Impact: `crates/ff-dsp/src/returns.rs` (`ReturnMixer::new`, `process`, `pending`, `configure`, which must index built-in stages only), `crates/ff-dsp/src/render.rs` (`prepare_plugins`, the return pending check at 386–418), `crates/ff-engine/src/query.rs:499`, `crates/ff-engine/src/query_wav.rs:63`. Tests that depend on it: `crates/ff-dsp/tests/returns.rs`, `crates/ff-dsp/tests/meters.rs:158`, `crates/ff-cli/tests/measure.rs`, `crates/ff-engine/tests/effect_render.rs`. Test gap: no test renders a hosted effect on a return or checks a return tail with a hosted plugin. About 300 authored lines.

Accepted limits: A CLAP return effect adds 64 frames plus its own latency to the wet signal, with no compensation. Offline renders prepare a CLAP return effect even if its sends are silent for the whole song, as long as a participating track sends to it.

## 17. Acceptance
- `crates/ff-engine/tests/effect_render.rs`, using the fixture:
  - A track at -inf dB with a 0 dB send to a return holding `ff.effect` renders only the return's echoes, and the automatic tail runs until they decay.
  - The same return with the effect bypassed renders the plain send.
  - A reverb before the CLAP effect is processed in chain order.
  - A missing descriptor fails with `clap_unavailable`, naming `r1` and the effect ID.
- `crates/ff-cli/tests/measure.rs`: `-p` `measure --return r1` reports a level and duration that include the echoes.
- `crates/ff-dsp/tests/returns.rs` and `crates/ff-dsp/tests/meters.rs` pass unchanged.
