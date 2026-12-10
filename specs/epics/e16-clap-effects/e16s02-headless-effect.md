# e16s02: Process a CLAP effect headlessly in ff-clap

## Requirements
ADDED: **Before:** every activation path assumes an instrument. `owner.rs` `activate()` (`crates/ff-clap/src/owner.rs:390–410`) loads through `load_instrument`, which looks the ID up with `catalog.instrument(id)` (`crates/ff-clap/src/owner.rs:360`), and calls `instrument_dialect()`, which rejects audio inputs (`crates/ff-clap/src/instrument.rs:86–94`). `OfflineInstrument::block` passes `InputAudioBuffers::empty()` (`crates/ff-clap/src/offline.rs:310`). The fixture's `create_plugin` makes only synths (`crates/ff-clap/src/discovery/fixture.rs:100–110`). **After:**

- `Message::Prepare` carries a role, `Instrument` or `Effect`. For `Effect`, activation looks the ID up with `catalog.effect(id)` and validates the ports with a new `effect_layout()`. The plugin must have one main input port and one main output port, both stereo; other ports are left unconnected. Otherwise it fails with a new `ClapError::EffectLayout` ("CLAP effect requires one main stereo input and one main stereo output"). Note ports are not required, and the effect gets no note events. State restore and offline (`PluginRender`) mode work as for instruments.
- The headless state functions from e15s01 (`describe_state`, `edit_state`) accept an effect descriptor as well as an instrument descriptor. They don't process audio, so they skip the port checks. Presets for effects come in e16s14.
- New public `ff_clap::prepare_effect(id, rate, state)` and `prepare_live_effect(id, rate, state)` return an `OfflineEffect`. It shares `OfflineInstrument`'s owner handle, restart wait, event buffer, e15s05 parameter queue, e15s09 `ParamEdge` merge and `Drop` disposal. Its `process(input, params, time)` takes up to `BLOCK_FRAMES` stereo input frames, the block's `ParamEdge`s and a `BlockTime`, and fills an output read with `sample(offset)`. `latency()` returns the frames reported by `clap.latency` at activation, or 0 without the extension. `state_handle()` works as for instruments.
- `process` reports whether the effect still rings, so renders can wait for tails. The rule lives in ff-clap so that ff-dsp only reads a flag:
  - `SLEEP` does not ring.
  - `TAIL` with a finite `clap.tail` length rings until that many frames after the last input frame above -90 dBFS.
  - `CONTINUE`, or `TAIL` with an infinite or missing length, rings until the output has stayed below -90 dBFS for 2 seconds.
  - `CONTINUE_IF_NOT_QUIET` rings while the output is above -90 dBFS.
- The fixture implements `ff.effect` as a stereo feedback echo. Its delay is a tenth of the sample rate. It has Feedback (ID 1, 0 to 0.9, default 0.5) and Mix (ID 2, 0 to 1, default 0.5) parameters, which are saved in its state, and it returns `TAIL` with a finite `clap.tail`. `fixture-live.clap` adds three variants. `ff.effect.latency` reports 32 frames through `clap.latency` and delays its output by 32 frames. `ff.effect.endless` returns `CONTINUE`. `ff.effect.mono` has a mono input and is refused. The test-synth feature exports `fixture_edit_feedback`, which changes a live effect's Feedback, as `fixture_edit_gain` does for the synth.

Reason for Depth: `OfflineEffect` is a second public processor type rather than an input argument on `OfflineInstrument`. Instruments and effects differ in their port contract, in note events and in when they are allowed to ring, and a single type would need run-time checks on every block.

Dependencies: [OK] clack-host `audio_ports`, `latency` and `tail` extensions, already in the clack-extensions version e14 uses. [OK] clack-plugin for the fixture under `test-synth`. No new crates.

Impact: `crates/ff-clap/src/owner.rs` (`Message::Prepare`, `activate`), `crates/ff-clap/src/instrument.rs` (new `effect_layout` beside `instrument_dialect`), `crates/ff-clap/src/offline.rs` (`block` input buffers, ring rule), new `crates/ff-clap/src/effect.rs`, `crates/ff-clap/src/lib.rs` exports, `crates/ff-clap/src/discovery/fixture.rs` and a new `fixture/echo.rs`. Callers of `Message::Prepare`: `prepare_instrument*` and `prepare_live_instrument`, which pass the `Instrument` role. Tests: `crates/ff-clap/tests/headless_note.rs`, `host_events.rs`, `params.rs` (e15) and `discovery.rs` must pass unchanged. Test gap: nothing tests a plugin with audio input. About 450 authored lines, half of them fixture.

Accepted limits: Latency is read once at activation; a plugin that changes its latency later must be reloaded before the report changes. The 2-second quiet rule can cut an infinite-tail echo whose repeats are more than 2 s apart after a silent gap; a fixed `--tail` avoids this. Effects get transport and parameter events only, never notes.

## 17. Acceptance
- New `crates/ff-clap/tests/headless_effect.rs`:
  - An impulse into `ff.effect` gives echoes every rate/10 frames, scaled by Mix and Feedback, at 44.1, 48 and 96 kHz.
  - State saved after `fixture_edit_feedback(0.8)` and restored into a fresh effect reproduces the same output.
  - `ff.effect.latency` reports `latency() == 32` and `ff.effect` reports 0.
  - `ff.effect.mono` fails with `ClapError::EffectLayout`.
  - `prepare_effect` on an instrument ID and `prepare_instrument` on `ff.effect` both fail with `MissingDescriptor`.
  - The ring flag follows each status: the finite tail stops on time, `ff.effect.endless` stops after 2 s of quiet output, and silence fed to a sleeping effect does not ring.
- e15s01's `describe_state("ff.effect", …)` lists Feedback and Mix.
- `headless_note`, `host_events`, `params` and `discovery` pass, and `bash tools/check.sh unsafe` passes with no new unsafe call site.
