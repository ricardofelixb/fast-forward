# e07s06 — A cutoff lane sweeps one track's filter

## 1. Story

As a musician, I draw a filter sweep on one track and hear that track open up across its repeats, live and in
the render, while another track on the same patch and the patch itself stay as they were.

## 2. Type, risk, context

- Type: feature (sound, offline and live). Risk: P0. BCPs: 5.
- Depends on: e07s05 (cutoff lanes and target resolution), and through it e07s03 (the frame-value function, the
  live lane `Change`).
- Shared reference: `scope.yaml` (constraints "One evaluation", "A lane changes its own track only" and on the
  audio thread), `ableton-reference.md` "Audible results to expect".

Accepted limits: `ff patch audition` and the patch panel use and show the patch's own cutoff; the first 10 ms
after a lane edit differ from a render; a lane cannot automate resonance or any other block parameter.

## 3. Context

Each `TrackMixer` owns its own `CompiledPatch` (`crates/ff-dsp/src/lib.rs:237`), built from the shared `Patch`.
A filter node's settings are `[cutoff, resonance, keytrack, mode0, mode1, mode2]` in exposed units
(`crates/ff-dsp/src/graph.rs`, `crates/ff-dsp/src/blocks.rs:135`), and `Filter::sample`
(`crates/ff-dsp/src/blocks/filter.rs`) recomputes its frequency from the cutoff, the keytrack and the modulation
input on every sample, so the cutoff may change on every frame. `CompiledPatch::configure` updates sounding
voices and the template for later ones (`crates/ff-dsp/src/graph.rs:223`, `:280`).

Purpose and contract of the override: for a track with an enabled, resolved cutoff lane, the cutoff setting of
that block on that track's compiled patch is the lane's frame value. Contract: it is applied after the node's
own settings ramp, to sounding voices and to later ones; it replaces the cutoff only; it never writes to a
`Patch`; when the lane stops applying, the node returns to the patch's cutoff.

Files touched: `crates/ff-dsp/src/{graph.rs, lib.rs, mixer.rs, automation.rs}`, `crates/ff-engine/src/live.rs`
(only if the lane `Change` needs the resolved block), `crates/ff-dsp/tests/automation_filter.rs (new)`,
`crates/ff-engine/tests/{live_automation_filter.rs (new), realtime.rs}`,
`crates/ff-cli/tests/automation_sweep.rs (new)`, `AGENTS.md`.

No new external packages.

### Dependents

- **High risk from the impact map:** two tracks can share one patch definition, but each has its own DSP
  instance. A lane evaluated as a patch edit would affect every track using that patch; a lane wired only into
  live edit handling would be absent from WAV export and `measure` (`crates/ff-core/src/model/patches.rs:23`,
  `crates/ff-dsp/src/lib.rs:237`, `crates/ff-dsp/src/mixer.rs:661`, `crates/ff-engine/src/query.rs:170`). The
  first two acceptance tests below exist for this.
- `live_changes` turns a same-shape patch edit into a per-block `Change::Block` with a 10 ms ramp and anything
  else into a rebuilt `Change::Patch` with a crossfade (`crates/ff-dsp/src/mixer.rs:661`). Held-note cutoff
  edits are covered by `crates/ff-engine/tests/live_edits.rs:35`. With a lane on the block, a `block set` of
  its cutoff changes the base only; a rebuilt patch must come up with the lane already applied; the lane's
  block is resolved off the audio thread each time the patch or the lane changes.
- `CompiledPatch::configure` recalculates envelope release when an envelope changes; a cutoff override must
  not trigger that, and must not change slot reuse or render tails. Offline precomputes note slots; live picks
  them at trigger time (`crates/ff-dsp/src/render.rs:153`, `:222`).
- A cross-track clip move uses the destination's patch (`crates/ff-engine/tests/live_clips.rs:65`): the moved
  notes sound under the destination track's lanes.
- Audition compiles its own patch (`crates/ff-dsp/src/mixer.rs:782`) and has no lane.
- Untested before this story: shared-patch isolation of anything that varies per track.

## 5. Requirements

#### MODIFIED: Filter cutoff of a track

**Before:** a track's filter uses the cutoff stored in its patch, for the whole song.

**After:** for a note track with an enabled lane whose target resolves to a filter block, that block's cutoff
at each project frame is the lane's value there (exponential between points), offline and live:

- The keytrack setting and anything cabled to the filter's cutoff input still apply on top, as they do on the
  patch's own cutoff.
- Sounding notes follow the lane; a note does not keep the cutoff it started with.
- Offline and live use the e07s02 frame-value function; live reads the transport's project frame, playing or
  stopped, with the seek, wrap and tempo behaviour of e07s03.
- A lane edit, a switch off or on, an undo, a `track patch` or a patch edit that changes whether or where the
  lane resolves moves the cutoff from its value before to its value after over 10 ms.
- A lane that is off or unresolved has no effect. No other track and no `Patch` changes.
- The callback does not allocate, free or lock for any of this.

#### MODIFIED: Documents

**Before:** `AGENTS.md` says cutoff lanes can be stored.

**After:** it gives the sweep example and says to check it with `ff measure --track t1` and `centroid_hz`.

## 17. Acceptance

The targeted tests below pass and the pull request's full `ci` check is green.

Checked by tests in `crates/ff-dsp/tests/automation_filter.rs` (new), with t1 and t2 on one patch, a one-bar
clip on each repeated eight times, and a t1 lane `filter1.cutoff` 200 Hz → 8000 Hz over beats 0–32:

- t2's track render is byte-identical with and without t1's lane, and the project's patches are equal before
  and after rendering.
- A single-point lane at 500 Hz renders t1 within 1e-6 of the same project with no lane and the patch's
  cutoff set to 500.
- t1's spectral centroid rises from each bar to the next, and the last bar's is at least twice the first's.
- With an envelope cabled to the cutoff, the lane render differs from the lane render without the cable; with
  keytrack 1, a note an octave higher is brighter than without keytrack.
- A lane that is off, and a lane on a block the patch does not have, render byte-identically to no lane.
- The render's length and tail with the lane equal those without it.

Checked by tests in `crates/ff-engine/tests/live_automation_filter.rs` (new):

- Playing from zero for four bars equals the render within 1e-6; so does play after a seek to beat 12 with a
  clip starting at beat 16; with the song loop on, the third pass equals the first.
- While a note is held, `automation set` to 300 Hz at the current beat lowers the output's centroid within
  20 ms without a step larger than the same change made with `block set`; `undo` raises it again.
- While playing, `track patch t1` to a patch without `filter1` plays that patch unchanged, and `undo` brings
  the sweep back at the value for the current beat.
- t2, playing the same patch at the same time, equals its lane-free samples throughout.

Checked in `crates/ff-engine/tests/realtime.rs`: a new
`callback_neither_allocates_nor_frees_with_cutoff_lanes` case plays a sweep for a second with a lane edit in
every block, a seek and a wrap.

Checked by tests in `crates/ff-cli/tests/automation_sweep.rs` (new), with `-p`: after the two `automation set`
commands, `measure --track t1 --from 28 --to 32 --json` has a higher `centroid_hz` than `--from 0 --to 4`;
`measure --track t2 --json` and `patch show <patch> --json` print the same bytes as before the lane; after
`automation enable t1 filter1.cutoff off` t1's two measurements are equal.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-dsp --locked --test automation_filter --test patch_engine
cargo test -p ff-engine --locked --test live_automation_filter --test realtime --test live_edits --test live_clips
cargo test -p ff-cli --locked --test automation_sweep
```
