# e07s03 — A volume lane plays live like the render

## 1. Story

As a musician, I press play anywhere in the song, seek, loop a section or edit a breakpoint while it plays, and
the track's volume is always where the lane says for that beat, so that what I hear is what I will render.

## 2. Type, risk, context

- Type: feature (live sound). Risk: P0. BCPs: 5.
- Depends on: e07s02 (the frame-value function and the per-frame gain).
- Shared reference: `scope.yaml` (constraints "One evaluation" and on the audio thread; decision that a lane
  applies also when stopped), `ableton-reference.md` rows 1 and 16.

Accepted limits: after a lane edit, or an undo of one, the gain moves to the new value over 10 ms, so those
10 ms differ from a render; the mixer's fader and `ff mixer` keep showing the base volume; `ff patch audition`
uses the base volume.

## 3. Context

The live engine passes `Some(transport.project_frame())` to `Mixer::next_live_frame` while playing and `None`
while stopped (`crates/ff-engine/src/live.rs`), and `Transport::project_frame` rounds as the render does
(`crates/ff-engine/src/transport.rs`). A live track multiplies by a static `gain` and a 10 ms `Ramp`
(`sample_live`, `crates/ff-dsp/src/mixer.rs:575`). `live_changes` (`crates/ff-dsp/src/mixer.rs:610`) turns a
project edit into `Change` values off the audio thread; a lane-only edit matches none of them today.

Purpose and contract of the lane change: a new `Change` carries one track's lane data to the audio thread.
Contract: the data is built and reference-counted on the session thread, swapped in by the callback without
allocating, and the data it replaces travels back to be dropped on the session thread, as `Change::Notes` does.

Files touched: `crates/ff-dsp/src/{mixer.rs, lib.rs}`, `crates/ff-engine/src/live.rs`,
`crates/ff-engine/tests/{live_automation.rs (new), realtime.rs}`, `crates/ff-cli/tests/automation_live.rs (new)`.

No new external packages.

### Dependents

- `EngineInput::update_with_commit` computes changes off the audio thread; `live_changes` compares mixer
  scalars, sends, clip contents and patch definitions separately (`crates/ff-engine/src/live.rs:171`,
  `crates/ff-dsp/src/mixer.rs:661`). The lane comparison is one more, by `Arc` identity then by value; a lane
  edit must not also produce `Change::Notes` or a patch rebuild.
- The callback schedules per frame, passes no project frame while stopped, and repositions on seek and on the
  song-loop wrap (`crates/ff-engine/src/live.rs:214`, `:377`, `:422`, `:556`); tempo changes keep the beat and
  re-anchor the clock (`crates/ff-engine/src/transport.rs:129`, `:155`). A callback-frame counter cannot stand
  in for song time: the lane is read at the transport's project frame, playing or stopped.
- Static volume and pan edits ramp over 10 ms (`crates/ff-engine/tests/live_mixer.rs:55`); tempo and onset
  boundaries and live/offline parity are covered by `crates/ff-engine/tests/transport.rs:37`, `:104`; no
  callback allocation during loop edits by `crates/ff-engine/tests/realtime.rs:138`; stopped audition by
  `crates/ff-engine/tests/audition.rs:105` (audition compiles its own patch at `crates/ff-dsp/src/mixer.rs:782`
  and keeps the base volume). All stay green.
- `ff meters` reads post-fader peaks, so a track's peak follows its lane with no change there.
- Untested before this story: value recovery after a seek or a wrap, and lane edits while playing.

## 5. Requirements

#### MODIFIED: Track gain live

**Before:** a live track's gain is its static strip gain, ramped over 10 ms when an edit changes it.

**After:** for a track with an enabled `volume` lane the gain at each frame is the e07s02 gain for the
transport's project frame:

- Playing from any beat, the first frame already has the lane's value for that beat. After `seek` and after
  the song loop wraps, the next frame has the value for the new position, with no ramp from the old one.
- Stopped, the gain is the lane's value at the stopped playhead, so keyboard notes sound at that level.
- After `ff tempo`, the value follows the beat, not the elapsed time.
- When an edit changes the lane (any `automation` command, an undo or redo, a batch, `open`), or adds or
  removes it, the gain moves from the value before to the value after over 10 ms and then follows the lane.
- Mute, solo and pan edits keep their 10 ms ramps and combine with the lane.

#### ADDED: `Change` for lanes

A lane edit reaches the callback as one `Change` per changed track, built in `live_changes`. The callback does
not allocate, free or lock when it applies one; replaced data is retired to the session thread.

## 17. Acceptance

The targeted tests below pass and the pull request's full `ci` check is green.

Checked by tests in `crates/ff-engine/tests/live_automation.rs` (new), with a lane 0 → −60 dB over beats 0–32:

- Playing from zero for four bars gives the samples of `Render` for the same range within 1e-6.
- With a clip that starts at beat 16, a seek to beat 12 and then four bars of play give the samples of the
  render of beats 12–28 within 1e-6.
- With the song loop on bars 1–2 and a lane that falls across them, the third pass equals the first pass
  sample for sample.
- Stopped at beat 16, a keyboard note peaks 30 dB (±0.5) below the same note with no lane; after a stopped
  seek to beat 0 it peaks within 0.1 dB of the lane-free note.
- While a held note plays, `automation set` at the current beat to −20 dB brings the output within 0.5 dB of
  the new value after 10 ms, no later sample pair steps by more than the same edit made with `track volume`
  does, and `undo` brings the old level back the same way.
- After a tempo change from 120 to 60 at beat 8, the gain at beat 16 is the lane's value at beat 16.
- `track mute` and `track solo` still silence and restore the track while its lane plays.

Checked in `crates/ff-engine/tests/realtime.rs`: a new
`callback_neither_allocates_nor_frees_with_lane_edits` case sends a lane edit in every block for a second of
playback, with a seek and a loop wrap inside it, and counts no allocation and no free in the callback.

Checked by tests in `crates/ff-cli/tests/automation_live.rs` (new), against `ff serve --no-audio --no-midi`:
`automation set` makes `status --json` report `dirty`; `automation list --json` and `measure --track t1 --json`
answer the same live as with `-p` on the saved file; `undo` removes the point and `redo` restores it;
`save`, `quit` and a new `serve` on the file list the same lane.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-engine --locked --test live_automation --test realtime --test transport --test live_mixer
cargo test -p ff-cli --locked --test automation_live
```
