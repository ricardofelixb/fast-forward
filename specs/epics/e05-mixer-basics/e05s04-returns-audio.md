# e05s04 — Returns heard offline and live

## 1. Story

As a musician, I send two tracks to one reverb return and hear them share the same room, in `ff render` and
while the song plays, and I change a send, a return's volume or its reverb size during playback without a click,
so that one effect serves the whole mix.

## 2. Type, risk, context

- Type: feature. Risk: P0 (new per-frame work and new live changes in the audio callback). BCPs: 8.
- Depends on: e05s02 (master stage the returns feed), e05s03 (returns and sends in the model).
- Shared reference: `specs/epics/e05-mixer-basics/architecture.md` §2 (sends, returns), §3, §6.

Accepted limits: adding or removing a return, or adding or removing an effect on one, rebuilds that return's
effect chain, so its tail (reverb decay, delay echoes) restarts from silence; the return's effects keep their
settings across the rebuild. `ff render --track t1` and `ff measure --track t1` stay the dry strip, without the
returns it feeds.

## 3. Context

After e05s03 returns and sends exist only in the document. `Mixer` (`crates/ff-dsp/src/lib.rs`) owns one
`TrackMixer` per track and, after e05s02, a `Master`. The live mixer swaps track slots through
`Change::Layout(Layout { slots, previous })` built off the audio thread by `live_changes`
(`crates/ff-dsp/src/mixer.rs:472`), and returns replaced data through `Retired`. Effects (`Effect::new`,
`Effect::settings`, `Effect::configure`, `Effect::process` in `crates/ff-dsp/src/effects.rs`) preallocate their
lines at construction and clamp to `CEILING`.

This story adds `ReturnMixer` (`crates/ff-dsp/src/returns.rs`, new) and per-track send gains, and wires them in
offline and live as architecture.md §2–§3 describe.

Purpose and contract: returns are part of the mix wherever the mix is computed: `ff render`, `ff measure`, live
playback. Contract: a project with returns but no sends renders bit-identically to one without returns (an
effect fed silence outputs silence, or the return is skipped while its input and tail are silent); the audio
callback allocates, frees and locks nothing when any of these change live.

Files touched: `crates/ff-dsp/src/{lib.rs, returns.rs (new), strip.rs, mixer.rs, render.rs, effects.rs}`,
`crates/ff-engine/src/live.rs`, new tests, `crates/ff-engine/tests/realtime.rs`.

No new external packages.

### Dependents

- `Mixer::next_frame` (`crates/ff-dsp/src/lib.rs:100`) and `Mixer::at_rate` (`lib.rs:44`), shared with e04's
  audio sources (architecture.md §6).
- `Change`, `Layout`, `Mixer::change` and `live_changes` (`crates/ff-dsp/src/mixer.rs:127–143, 345–401,
  472–525`); the retire loop in `LiveEngine::read_controls` (`crates/ff-engine/src/live.rs:166`) gains
  `Mixer::retired_return`.
- `Render`'s automatic end (`crates/ff-dsp/src/render.rs`): a render must not end while a return's effect still
  has a tail, so the quiet check includes every unmuted return's `pending()`.
- `Render::track_range` keeps rendering one track without returns or master.

## 5. Requirements

#### ADDED: `ReturnMixer` (`crates/ff-dsp/src/returns.rs`)

- `ReturnMixer::new(ret: &Return, rate: u32)` builds the effect chain in order, the return's gains
  (`volume × pan_gains`, `[0, 0]` when muted) and a zeroed input accumulator.
- `add_input(&mut self, frame: Stereo, gain: f32)`, `process(&mut self) -> Stereo` (runs the chain on the
  accumulated input, clears it, applies the gains), `pending() -> bool`, `configure(block, settings, frames)`.

#### MODIFIED: Mix order

**Before:** tracks sum into the master.

**After:** each frame, each track's strip output is added to the master sum and, for each send,
`strip × send gain` into that return's input; then every return processes and adds to the master sum; then the
audition, then `Master::process`. Track send gains are a `Box<[f32]>` per `TrackMixer`, one slot per return,
zero where the track has no send.

#### ADDED: Live return changes

- `live_changes` sends `Change::Sends(track, Box<[f32]>)` when a track's sends differ, `Change::ReturnGain` when a
  return's volume, pan or mute differ, `Change::ReturnBlock` when only a return effect's settings differ (ramped
  through `configure` like track effects), and `Change::Returns(ReturnLayout)` when returns are added or removed
  or a return's effect list changes, with unchanged returns moved across, not rebuilt, and every track's send
  slice rebuilt to the new return count in the same change.
- Send and return gain changes ramp over the 10 ms fade.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-dsp/tests/returns.rs` (new):

- Two tracks sending at 0 dB to a return with one `drive` block at `mix` 1 render the same as each track's dry
  strip plus `drive` of their sum, within 1e-6.
- A return with a reverb and no sends renders bit-identically to the same project without the return.
- A muted return contributes nothing; muting a track also silences its send; soloing a track that sends keeps the
  return playing (solo-safe).
- A one-beat note sent to a reverb return renders past the note's end until the reverb tail is quiet: the render
  is longer than the same project without the send.
- Send level -6 dB halves the return's input (checked on a `drive` return at `amount` 0, which is linear below
  the ceiling).

Checked by tests in `crates/ff-engine/tests/live_returns.rs` (new) and `crates/ff-engine/tests/realtime.rs`:

- Live and offline give the same samples for a project with two sends and a delay return, playing from beat 0.
- During playback, `send set`, `return volume`, `return mute` and `return effect set r1 reverb1.size 0.9` ramp
  with no step larger than the fade allows; `return add` and `return effect add` take effect within one buffer
  and keep the other returns' tails.
- The realtime allocation test adds a return, a send, a send level change, a return effect setting and a return
  removal during playback, and counts zero allocations and frees in the callback.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
tmp=$(mktemp -d)
"$ff" project new "$tmp/song.ffp"
"$ff" -p "$tmp/song.ffp" track add lead
"$ff" -p "$tmp/song.ffp" note add t1 C4 0 1
dry=$("$ff" -p "$tmp/song.ffp" measure --json)
"$ff" -p "$tmp/song.ffp" return add verb --effect reverb
"$ff" -p "$tmp/song.ffp" measure --json | jq -e --argjson dry "$dry" '.peak_dbfs == $dry.peak_dbfs and .duration_s == $dry.duration_s'
"$ff" -p "$tmp/song.ffp" send set t1 r1 0
"$ff" -p "$tmp/song.ffp" measure --json | jq -e --argjson dry "$dry" '.duration_s > $dry.duration_s and .rms_dbfs != $dry.rms_dbfs'
"$ff" -p "$tmp/song.ffp" return mute r1
"$ff" -p "$tmp/song.ffp" measure --json | jq -e --argjson dry "$dry" '.rms_dbfs == $dry.rms_dbfs'
"$ff" -p "$tmp/song.ffp" render "$tmp/out.wav"
rm -rf "$tmp"
```
