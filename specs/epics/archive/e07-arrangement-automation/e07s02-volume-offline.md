# e07s02 — A volume lane is heard in render and measure

## 1. Story

As a musician or an agent, I render or measure a song whose track has a volume lane and hear the fade across
every repeat of its clip, so that I can check a fade with numbers before I play it.

## 2. Type, risk, context

- Type: feature (offline sound). Risk: P0. BCPs: 3.
- Depends on: e07s01 (lanes and `value_at`).
- Shared reference: `scope.yaml` (constraint "One evaluation", decisions on holding, dB interpolation and the
  −60 dB floor), `ableton-reference.md` "Audible results to expect".

Accepted limits: live playback ignores lanes until e07s03; a fade ends at −60 dB, a gain of 0.001, not at
silence; `ff patch audition` uses the track's base volume.

## 3. Context

A track's gain is computed once, by `strip::strip_gains` (`crates/ff-dsp/src/strip.rs:29`), as
`10^(volume_db/20)` times the pan gains, or zero when the track is not audible, and `TrackMixer::sample`
(`crates/ff-dsp/src/lib.rs:358`) multiplies by it before the post-fader sends. Offline, the mixer's frame is the
project frame.

Purpose and contract of the frame value: one function gives a lane's value at a project frame, as
`value_at(frame / (rate × seconds per beat))`. Contract: it depends only on the lane, the tempo and the frame;
the render, `measure` and (from e07s03) the live engine all call it, and nothing else computes a lane value.

Files touched: `crates/ff-dsp/src/{lib.rs, strip.rs, render.rs}`, `crates/ff-dsp/src/automation.rs (new)`,
`crates/ff-dsp/tests/automation_volume.rs (new)`, `crates/ff-cli/tests/automation_measure.rs (new)`.

No new external packages.

### Dependents

- WAV and `measure` use `Render`, which pre-rolls from frame zero for a range and compensates the master's
  lookahead (`crates/ff-engine/src/query_wav.rs:54`, `crates/ff-engine/src/query.rs:235`,
  `crates/ff-dsp/src/render.rs:153`, `:222`). A range that starts inside a fade must get the lane's value at its
  own frames, not at the pre-roll's. Ranged WAV and measure agreement is covered by
  `crates/ff-cli/tests/measure.rs:179` and must stay green.
- Strip gain applies to notes and audio before post-fader sends and strip meters
  (`crates/ff-dsp/src/lib.rs:78`, `:157`, `:262`); sends are covered by `crates/ff-dsp/tests/returns.rs:22`.
  The lane replaces only the volume term, so sends and peaks follow it without their own code.
- Track-only render ignores mute and solo (`crates/ff-dsp/tests/render.rs:96`); it applies the lane.
- The render's quiet and tail test reads `track.gain != 0` (`crates/ff-dsp/src/render.rs`): a track with an
  enabled volume lane counts as sounding whenever it is audible, whatever its base volume.
- Return-only render zeros a strip with no static send; sends are not automated here, so that stays right.
- `live_changes` (`crates/ff-dsp/src/mixer.rs:661`) is not changed by this story; live mixers keep the base
  gain until e07s03.
- Untested before this story: any time-varying strip gain.

## 5. Requirements

#### MODIFIED: Track gain offline

**Before:** a track's gain is `10^(volume_db/20)` × pan gains for the whole render.

**After:** for a track with an enabled `volume` lane, the gain at each frame is `10^(v/20)` × pan gains, where
`v` is the lane's value at that frame; `volume_db` is not used for that track. Tracks without such a lane are
computed as before, sample for sample. Mute, solo and pan apply as before. This holds for `Scope::Mix`,
`Scope::Track` and `Scope::Return`, for `ff render` and for `ff measure` with any `--from`, `--to`, `--track`
and `--return`.

## 17. Acceptance

The targeted tests below pass and the pull request's full `ci` check is green.

Checked by tests in `crates/ff-dsp/tests/automation_volume.rs` (new), on a one-bar clip repeated eight times at
120 BPM:

- A lane with the single point −12 dB renders the track within 1e-6 of the same project with
  `track volume -12` and no lane, whatever `volume_db` is.
- With a lane 0 dB at beat 0 → −60 dB at beat 32 and base volume 0, the ratio of each sample above 1e-3 in the
  lane-free render to the same sample with the lane is `10^(-v/20)` within 1e-4, `v` being `value_at` of that
  frame's beat; after beat 32 the ratio is 1000.
- A render of beats 16–20 equals frames 16–20 of the full render within 1e-6.
- With a send to a return, the return-scope render falls with the lane; with the track muted the mix is silent
  and the track-scope render still fades; a hard-left pan stays hard left.
- A project without lanes takes the static-gain path: the existing expectations in
  `crates/ff-dsp/tests/{render.rs, returns.rs, pan_solo.rs}` pass unchanged.
- A track with base volume −60 and a lane at 0 dB keeps its release tail in the render.

Checked by tests in `crates/ff-cli/tests/automation_measure.rs` (new), with `-p`:

- After `automation set t1 volume 0 0` and `automation set t1 volume 32 -60`,
  `measure --track t1 --from 28 --to 32 --json` has an `rms_dbfs` at least 40 dB below `--from 0 --to 4`, and
  each bar's `rms_dbfs` is lower than the bar before.
- `ff render out.wav` and `ff measure --json` agree as in `measure.rs:179`.
- After `automation clear t1 volume` the two measurements are equal again.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-dsp --locked --test automation_volume --test render --test returns --test pan_solo
cargo test -p ff-cli --locked --test automation_measure --test measure
```
