# e06s08: Live meters in the track headers

## 1. Story

As someone arranging a song, I can see left and right levels and falling peak marks on each header even when the mixer is closed.

## 2. Type, risk, context

Feature, P1, 5 BCPs. Depends on e05s05 for the bank and stopped-meter wakeup, e05s06 for the existing meter consumers, e05s07 for mixer and track-list controls, and e06s05 for header columns. Runs beside e06s10.

Accepted limits: the bank still meters at most 256 tracks and returns combined; an unslotted strip shows a silent well. No new audio-thread work. The zero-allocation requirement covers meter sampling, lookup and decay, not the window's ordinary egui layout and paint buffers. Headless screenshots show silent wells; shape and level tests supply synthetic readings.

## 3. Context and dependents

`MeterBank::read` in `crates/ff-dsp/src/meter.rs:102–137` takes a seqlock snapshot and allocates the strip vector and a string per ID. `SessionHandle::meters` in `crates/ff-engine/src/session.rs:649–654` calls it with audio, or `silent_meters` with no audio. It is called once by `App::draw` in `crates/ff-ui/src/app.rs:245`. Main already schedules playback redraws and a 33 ms timer for stopped meter activity. The engine's stopped-meter publication wakes a sleeping window via `SessionHandle::subscribe`. Do not replace this wakeup with permanent polling.

- `crates/ff-engine/src/query.rs::meters` and DSP/engine `tests/meters.rs` consume the owning `MeterReading`; `ff meters --json` and its snapshots stay unchanged. Preserve `MeterBank::read` and `SessionHandle::meters` with their current signatures, silence, order and limits.
- `crates/ff-ui/src/{transport_bar.rs,mixer_view.rs}` consume the same reading as each other. Switch both to the new borrowed frame here without changing the master and mixer paint rules until e06s09. Cover `crates/ff-ui/tests/{shell.rs,mixer_view.rs,mixer_mouse.rs}` and the inline mixer meter fixture.
- Add the meter slot to e06s05's column layout in `crates/ff-ui/src/track_list.rs::draw`. Keep row rectangles and accessible labels, leaving M/S cells clickable outside the well. Recheck `track_header`, `track_list_mixer` and `timeline_mouse`.
- The publisher, slot order, strip key encoding, DSP decay, levels and visible-reduction threshold stay as in `crates/ff-dsp/src/meter.rs` and `crates/ff-dsp/src/lib.rs`. Do not change audio behaviour.

Files: `crates/ff-dsp/src/{meter.rs,lib.rs}`, `crates/ff-engine/src/session.rs`, `crates/ff-ui/src/{app.rs,track_list.rs,transport_bar.rs,mixer_view.rs,mixer_view/meter.rs,lib.rs}`, `crates/ff-ui/src/live_meters.rs` (new), `crates/ff-ui/tests/meters_view.rs` (new), `crates/ff-ui/Cargo.toml`, `Cargo.lock`, `tools/shot/meters.scene` (new), `README.md`. `allocation-counter` [OK] already exists in workspace and engine dev-dependencies; inherit it for the UI test and run `bash tools/check.sh deny`.

## 5. Requirements

#### ADDED: In-place meter frame

- Add `MeterBank::read_into` and `SessionHandle::meters_into` with a caller-owned, defaultable frame. Use fixed-capacity strip storage, the bank's existing compact numeric keys with their track/return distinction, a master pair and limiter reduction. Expose lookup by existing ID without allocating or assuming bank order matches current rows. No-audio fills a silent frame and clears stale readings. Unmatched IDs read silent.
- Use the same seqlock copy and retry logic for the owning and in-place paths. In DSP share the existing numeric key mapping with lookup rather than defining another encoding in UI. Keep string creation and the old vector at the owning API boundary only. Use the existing atomic protocol unchanged. Reason for depth: the frame avoids building CLI strings on each UI redraw while keeping CLI output stable.
- Keep one frame on `App`, update it once per draw and pass the same view to all meter consumers. If an app method needs `&mut self`, use a field split or move and restore the frame without cloning it. No duplicate reads. Keep `visible_reduction` semantics and existing strip accessibility and numeric labels; ordinary label formatting is outside the allocation test.

#### ADDED: Header wells and falling marks

Reserve 12 px at the right inside each row. Draw two square-cornered vertical wells in `selection`, a bottom-up fill over the current -60 to 0 dBFS scale and a 1 px peak mark in `foreground`. Use the existing green/yellow/red thresholds. Peaks rise immediately per channel and fall at 40 dB/s, never below the current fill. Hide a peak at or below the floor. Keep peak state in bounded slots keyed by strip ID, plus a master pair, updated only from the sampled frame. Remap by key on topology changes and clear removed keys to prevent inheritance. An offscreen or silent meter does not keep repainting once its marks hit the floor.

Use egui frame time as an explicit input to the peak update, and schedule the existing stopped 33 ms repaint when levels or a still-visible mark need it. No scheduled meter repaint after the floor. Preserve the engine wakeup for stopped audition or MIDI. Reason for depth: one sample and peak calculation gives the header, master and mixer the same values even if a drawer opens mid-decay.

## 17. Acceptance

Compare the two read paths on track, return and master peaks, visible reduction, topology changes and no-audio reuse; the existing engine and DSP meter tests pass. Test `meters_view` with unequal L/R, no matching key, colour thresholds, fixed-time rise/decay and silence. Use `allocation_counter::measure` on repeated meter-only reads, lookup and peak updates, including no-audio, after setup; require zero allocations. Exercise a live bank with the existing fake-renderer pattern rather than opening a device. Check that a stopped silent window does not schedule a meter repaint and that a falling mark requests one until its floor. Keep the shell, mixer and header regressions green.

`meters.scene`: add two note tracks and one audio track, with the drawer closed. In both themes check for `selection` and the three stripe colours. Look at the three right-aligned pairs of dark wells; the M/S cells and text must stay separate from them. Movement is covered by tests, not by the silent screenshot.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh deny
cargo test -p ff-dsp --locked --test meters
cargo test -p ff-engine --locked --lib --test meters
cargo test -p ff-ui --locked --lib --test meters_view --test track_header --test track_list_mixer --test timeline_mouse --test shell --test mixer_view --test mixer_mouse
bash tools/shot.sh meters
```
