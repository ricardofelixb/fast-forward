# e05s02 — Master volume and a limiter on by default

## 1. Story

As an agent, I run `ff master volume -3` to turn the whole song down and rely on the master limiter, on by
default, so that `ff render`, `ff measure` and live playback never clip however many loud tracks I stack, and
`ff measure` tells me how hard the limiter worked.

## 2. Type, risk, context

- Type: feature. Risk: P0 (new stage on every sample of the audio callback and of every render). BCPs: 8.
- Depends on: e05s01. May run in parallel with e05s03 in a separate worktree.
- Shared reference: `specs/epics/e05-mixer-basics/architecture.md` §1, §2 (master, limiter, bypass identity),
  §3, §4.

Accepted limits: the ceiling (-1.0 dBFS), lookahead (1 ms) and release (100 ms) are fixed; the limiter measures
sample peaks, not true peaks; live playback carries the 1 ms lookahead uncompensated and the metronome click is
added after the limiter; the master has no pan.

## 3. Context

`Mixer::next_frame` in `crates/ff-dsp/src/lib.rs:100` sums the tracks and the audition slot and returns the
frame; `Render` in `crates/ff-dsp/src/render.rs` pulls frames and decides the end of an automatic render by a
quiet check; `query_wav::render` (`crates/ff-engine/src/query_wav.rs`) writes the WAV and `Render::measure`
feeds `ff measure`. `LiveEngine::process` (`crates/ff-engine/src/live.rs:150`) calls `mixer.process(frame)` then
`click.mix`. This story puts a `Master` stage at the end of `Mixer::next_frame`, so render, measure and live all
pass through it.

Purpose and contract: `Master` is the last processing before the device or the file. Contract: with the limiter
off and the master at 0 dB the output is bit-identical to e05s01's; with the limiter on, no output sample's
magnitude exceeds 10^(-1/20); any project whose peak stays under -1 dBFS renders bit-identically with the limiter
on or off, because `Render` compensates the lookahead.

Files touched: `crates/ff-core/src/{model.rs, model/file.rs, model/document.rs, registry.rs}`,
`crates/ff-dsp/src/{lib.rs, master.rs (new), mixer.rs, render.rs, measure.rs}`,
`crates/ff-engine/src/{query.rs, live.rs}`, `crates/ff-cli/src/output.rs`, `README.md`, `AGENTS.md`, CLI
snapshots, existing tests whose loud fixtures now limit, new tests, and the inline test projects that gain
`master` (architecture.md §1): `crates/ff-core/tests/file.rs`, `crates/ff-dsp/tests/{render.rs, effects.rs, factory_kit.rs}`,
`crates/ff-cli/tests/live_session.rs`, `crates/ff-ui/tests/timeline_view.rs`.

No new external packages.

### Dependents

- `Mixer::next_frame` and `Mixer::process` serve `Render::next_frame` (`crates/ff-dsp/src/render.rs:151`) and
  `LiveEngine::process`; the audition slot (`AuditionSlot::mix`) moves before the master stage.
- `Render::read`, `Render::max_frames`, `Render::beat_range` (`crates/ff-dsp/src/render.rs:115–150`) must keep
  their frame counts with the lookahead compensation.
- `Measurement` (`crates/ff-dsp/src/measure.rs`) and `MeasureReport` (`crates/ff-engine/src/query.rs:19`) gain
  `limiter_reduction_db`; the `ff measure` text output in `crates/ff-cli/src/output.rs` and its snapshots.
- Tests that render full-scale material may now see the limiter: `crates/ff-dsp/tests/{render.rs, effects.rs,
  factory_kit.rs, measure.rs}`, `crates/ff-cli/tests/{measure.rs, notes_to_wav.rs, effects_and_kit.rs}`. Each
  changed expectation is explained in the pull request.
- e04 shares `Render::build` and the quiet check (architecture.md §6).

## 5. Requirements

#### ADDED: Master in the model

- `Project.master: Master { volume_db: f64, limiter: bool }`, required and written on every save; new
  projects get `volume_db: 0.0`, `limiter: true`. A file without `master` fails with serde's
  ``missing field `master` `` error. Every inline test project gains `"master": {"volume_db": 0.0,
  "limiter": false}` when its expected samples were recorded unlimited and are above -1 dBFS, and
  `"limiter": true` otherwise, so no existing expectation changes without a reason. `normalize()` checks `volume_db` in `VOLUME` with `master volume must be from -60 to 6 dB`.

#### ADDED: `master volume <db>` and `master limiter [on|off]`

- `master volume` takes dB in `VOLUME`; outside it fails with `invalid_volume`. Example `ff master volume -3`.
- `master limiter` toggles without `on`. Example `ff master limiter off`.
- Text output: `Master at -3.0 dB.`, `Limiter on.`, `Limiter off.`

#### ADDED: `Master` stage (`crates/ff-dsp/src/master.rs`)

- `Master::new(master: &ff_core::Master, rate: u32)` allocates the lookahead delay and the sliding-window minimum
  buffer once, sized for the given rate.
- `Master::process(&mut self, frame: Stereo) -> Stereo`: master gain (ramped live), then the limiter as
  architecture.md §2. `Master::latency() -> usize` is the lookahead in frames; `Master::max_reduction_db()` is the
  largest reduction since construction.
- Bypass: turning the limiter off moves its gain target to 1.0 over the release time; the delay stays in the path
  so latency never changes.

#### MODIFIED: Mixer output

**Before:** `Mixer::next_frame` returns the track sum plus the audition.

**After:** it returns `master.process(track sum + audition)`. `Render` runs `latency()` extra frames and drops the
first `latency()` output frames, so the rendered audio and its length are aligned as before.

#### ADDED: Live master changes

- `Change::Master { gain: f32, limiter: bool }` from `live_changes` when `master` differs; applied by ramping the
  gain over the 10 ms fade and switching the limiter target. No allocation in the callback.

#### MODIFIED: `ff measure`

**Before:** mix measurements report peak, RMS, LUFS, centroid, clipped samples and silence.

**After:** mix measurements also report `limiter_reduction_db` (≤ 0.0, the largest gain reduction; `0.0` when off
or idle). `--track` measurements stay pre-master and report `0.0`. Text output adds `limiter -2.4 dB` when the
reduction is below -0.05 dB.

#### MODIFIED: Documents

**Before:** AGENTS.md says to keep `peak_dbfs` below -1 and `clipped_samples` at 0.

**After:** AGENTS.md and README add that the master limiter is on by default at -1 dBFS, that
`limiter_reduction_db` shows how hard it works, and `ff master limiter off` to hear the raw sum.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-dsp/tests/master.rs` (new):

- Eight full-volume tracks playing the same chord: with the limiter on the render's `peak_dbfs <= -1.0` and
  `clipped_samples == 0`, and `limiter_reduction_db < 0`; with it off, `peak_dbfs > -1.0`.
- A quiet project (peak below -6 dBFS) renders bit-identically with the limiter on and off, and bit-identically
  to a render with master volume 0 and limiter off; the first note onset lands on the same sample as before.
- `master volume -6` halves every sample of a quiet render within 1e-6 relative error.
- A single-sample full-scale impulse comes out at or below the ceiling, with the gain already reduced at the
  impulse (lookahead works) and back within 0.1 dB of unity 500 ms later (release).

Checked by tests in `crates/ff-engine/tests/live_master.rs` (new) and `crates/ff-engine/tests/realtime.rs`:

- Live `master volume -12` during playback ramps over the fade with no step larger than the fade allows;
  `master limiter off` during limiting raises the level gradually over the release, not in one step.
- The realtime allocation test gains a master volume and a limiter change during playback and counts zero
  allocations and frees in the callback.

Checked through the CLI in `crates/ff-cli/tests/mixer.rs` and `crates/ff-cli/tests/measure.rs`:

- A file without `master` fails to load naming the field (`crates/ff-core/tests/file.rs`).
- `ff -p song.ffp master volume -3` prints `Master at -3.0 dB.`; `master volume 9` fails with `invalid_volume`;
  `ff state --json` shows `master`; undo restores it.
- `ff measure --json` on a loud project shows `limiter_reduction_db < 0`; the text output is pinned by a
  snapshot.
- `ff commands --json` lists `master volume` and `master limiter`; the snapshots are updated and reviewed.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
tmp=$(mktemp -d)
"$ff" project new "$tmp/song.ffp"
for i in 1 2 3 4 5 6 7 8; do
  "$ff" -p "$tmp/song.ffp" track add "t$i"
  "$ff" -p "$tmp/song.ffp" track volume "t$i" 6
  "$ff" -p "$tmp/song.ffp" note add "t$i" C3 0 2 --vel 127
  "$ff" -p "$tmp/song.ffp" note add "t$i" G3 0 2 --vel 127
done
"$ff" -p "$tmp/song.ffp" state --json | jq -e '.master.limiter == true and .master.volume_db == 0'
"$ff" -p "$tmp/song.ffp" measure --json | jq -e '.peak_dbfs <= -1.0 and .clipped_samples == 0 and .limiter_reduction_db < 0'
"$ff" -p "$tmp/song.ffp" render "$tmp/out.wav"
"$ff" -p "$tmp/song.ffp" master limiter off | grep -qx 'Limiter off.'
"$ff" -p "$tmp/song.ffp" measure --json | jq -e '.peak_dbfs > -1.0 and .limiter_reduction_db == 0'
"$ff" -p "$tmp/song.ffp" master volume -3 | grep -qx 'Master at -3.0 dB.'
! "$ff" -p "$tmp/song.ffp" master volume 9
rm -rf "$tmp"
```
