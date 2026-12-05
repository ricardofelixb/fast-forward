# e05s01 — Pan and solo per track

## 1. Story

As an agent, I run `ff track pan t1 -0.3` to place a track left of centre and `ff track solo t2` to hear one
track alone, even when it is muted, so that I can place sounds in the stereo field and check one part without
muting every other track by hand.

## 2. Type, risk, context

- Type: feature. Risk: P0 (changes the audio callback's gain path). BCPs: 8.
- Depends on: none.
- Shared reference: `specs/epics/e05-mixer-basics/architecture.md` §1, §2 (pan law, strip gain), §3, §4.

Accepted limits: solo is additive only (no exclusive solo); there is no window control for pan or solo yet
(e05s06, e05s07), the window only keeps working; `patch audition --track` keeps using the track's volume without
its pan.

## 3. Context

Track gain today is one number: `TrackMixer::gain(track, ignore_mute) -> f32` in `crates/ff-dsp/src/lib.rs:197`
returns 0 for a muted track and `10^(dB/20)` otherwise, `TrackMixer::sample` multiplies both channels by it, and
the live path ramps it through `LiveSchedule.gain: Ramp<1>` with `Change::Gain(usize, f32)` sent by
`live_changes` in `crates/ff-dsp/src/mixer.rs:472` when a track's volume or mute differs. This story makes the
gain stereo and solo-aware, and puts the strip stage in a new `crates/ff-dsp/src/strip.rs` that e05s02–e05s04
build on and that e04 (audio clips) feeds into (architecture.md §6).

Purpose and callers of the touched code: `Project` in `crates/ff-core/src/model.rs` is the document every crate
reads; `normalize()` in `crates/ff-core/src/model/file.rs` validates loaded files; `Project::apply` in
`crates/ff-core/src/model/document.rs` executes edits; the registry in `crates/ff-core/src/registry.rs` drives
the CLI, socket and `:` prompt; `Render` in `crates/ff-dsp/src/render.rs` serves `ff render` and `ff measure`;
`Mixer` in `crates/ff-dsp/src/lib.rs` serves both `Render` and `LiveEngine::process` in
`crates/ff-engine/src/live.rs:150`. Contract kept: a project with every pan at 0 and no solo renders bit for bit
as before, and `Render::track_range` (`ff measure --track`) still renders one track even when it is muted.

Files touched: `crates/ff-core/src/{model.rs, model/file.rs, model/document.rs, registry.rs}`,
`crates/ff-dsp/src/{lib.rs, strip.rs (new), mixer.rs, render.rs}`, `crates/ff-engine/src/{query.rs, live.rs}`,
`crates/ff-cli/src/output.rs`, `README.md`, `AGENTS.md`, CLI snapshots, new tests, and the inline test projects
that gain `pan` and `soloed` (architecture.md §1): `crates/ff-core/tests/file.rs`, `crates/ff-dsp/tests/{render.rs, effects.rs, factory_kit.rs}`,
`crates/ff-cli/tests/live_session.rs`, `crates/ff-ui/tests/timeline_view.rs`.

No new external packages.

### Dependents

- `TrackMixer::gain` callers: `crates/ff-dsp/src/lib.rs:133–225`, `crates/ff-dsp/src/mixer.rs:372, 519`, and the
  audition gain in `crates/ff-engine/src/live.rs` (`EngineInput::audition`), which keeps volume only.
- `Change::Gain` is matched in `Mixer::change` (`crates/ff-dsp/src/mixer.rs:358–399`).
- `Render`'s quiet check reads `track.gain != 0.0` (`crates/ff-dsp/src/render.rs`); it becomes "either channel
  gain nonzero".
- `track list --json` rows in `crates/ff-engine/src/query.rs:71–83` and the text rows in
  `crates/ff-cli/src/output.rs:264–281`.
- `crates/ff-core/src/model/document.rs` and `crates/ff-engine/src/session.rs` match `Command` exhaustively; each
  new variant needs its arm in both.
- Command snapshots: `commands__commands_json.snap`, `commands__commands_text.snap`, `cli__help.snap`.

## 5. Requirements

#### ADDED: Pan and solo in the model (`ff-core`)

- `Track` gains `pan: f64` and `soloed: bool`, both required (no `#[serde(default)]`), written after `muted`
  on every save; `track add` and `Project::new` set 0.0 and false. `PAN: RangeInclusive<f64> = -1.0..=1.0` beside `VOLUME` in `registry.rs`; `normalize()` rejects
  an out-of-range pan with `track pan must be from -1 to 1`.
- `Project::any_soloed() -> bool` and `Project::audible(&Track) -> bool` as architecture.md §1.

#### ADDED: `track pan <track> <pan>` and `track solo <track> [on|off]`

- `track pan` takes a float in `PAN`; outside it fails with `invalid_pan`, message `pan must be from -1 to 1`,
  hint `Use -1 for hard left, 0 for centre, 1 for hard right.` Example `ff track pan t1 -0.3`.
- `track solo` toggles without `on`, like `track mute`. Example `ff track solo t1`.
- Text output: `Panned t1 to 30L.` (`C` at 0, percent rounded, `L`/`R` suffix), `Soloed t1.`, `Unsoloed t1.`

#### ADDED: Strip stage (`crates/ff-dsp/src/strip.rs`)

- `pub(crate) fn pan_gains(pan: f64) -> [f32; 2]` with θ = (pan + 1)·π/4, `[√2·cos θ, √2·sin θ]`; exactly
  `[1.0, 1.0]` at 0 (special-cased so centre is bit-exact).
- `pub(crate) fn strip_gains(project: &Project, track: &Track, ignore_mute: bool) -> [f32; 2]`: `[0, 0]` when not
  audible (unless `ignore_mute`), else `volume × pan_gains`.

#### MODIFIED: Track gain offline and live

**Before:** one mono gain per track; mute is the only silencer; `Change::Gain(usize, f32)` and `Ramp<1>`.

**After:** two gains per track from `strip_gains`; `Change::Gain(usize, [f32; 2])` and `Ramp<2>`;
`live_changes` recomputes and sends a gain for every track whose stereo gain changed whenever any track's
`volume_db`, `muted`, `soloed` or `pan` differs. The audio callback still allocates nothing.

#### MODIFIED: Fixtures and inline test projects

**Before:** inline project JSON in the tests spells out tracks without `pan` and `soloed`.

**After:** every one (architecture.md §1 list) carries `"pan": 0.0, "soloed": false` on each track, so it loads
under the required fields; expected values in those tests stay as they were.

#### MODIFIED: Track listing

**Before:** `track list --json` rows: `id, name, volume_db, muted, clips, notes`; text `{:+.1} dB` and
`(muted)`.

**After:** rows add `pan`, `soloed`, `audible`; text adds the pan (`C`, `30L`) after the volume and `(soloed)`
after `(muted)`.

#### MODIFIED: Documents

**Before:** README and AGENTS.md list track volume and mute.

**After:** the README command table gains `track pan` and `track solo` with one sentence on the pan law and solo
over mute; AGENTS.md "Driving `ff`" says pan is -1 to 1.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-core/tests/mixer_strips.rs` (new):

- `track pan t1 -0.3` sets `pan`; `track pan t1 1.5` fails with `invalid_pan` and changes nothing; undo and redo
  restore each value.
- `track solo t1` toggles; `track solo t1 on` twice stays on; a batch of two solos is one undo step.
- `audible`: no solo → `!muted`; t1 muted and soloed, t2 unmuted → t1 audible, t2 not; unsolo → t1 silent again.
- A file with `"pan": 2` fails to load with `track pan must be from -1 to 1`; a file without `pan` fails with
  serde's ``missing field `pan` `` error, and likewise for `soloed`; save → load round-trips both, and a saved
  file always contains both keys for every track.

Checked by tests in `crates/ff-dsp/tests/pan_solo.rs` (new):

- `pan_gains(0.0) == [1.0, 1.0]`, `pan_gains(-1.0)` ≈ `[√2, 0]`, and `gl² + gr² == 2` within 1e-6 across the
  range.
- A one-track project rendered with pan -1 has a silent right channel and a left channel √2 times the centred
  render; with pan 0 and no solo the existing render tests in `crates/ff-dsp/tests/render.rs` pass with their
  expected samples unchanged (only their inline projects gain `pan` and `soloed`).
- Two tracks, t1 muted and soloed, t2 playing: the mix equals t1 alone; with no solo it equals t2 alone.

Checked by tests in `crates/ff-engine/tests/live_mixer.rs` (new) and `crates/ff-engine/tests/realtime.rs`:

- Live: soloing t2 while two tracks play ramps t1 to silence over the 10 ms fade with no sample step larger than
  the fade allows; panning live moves the level between channels the same way.
- The realtime allocation test gains a pan change and a solo change during playback and still counts zero
  allocations and frees in the callback.

Checked through the CLI in `crates/ff-cli/tests/mixer.rs` (new) and the snapshots:

- `ff -p song.ffp track pan t1 -0.3` prints `Panned t1 to 30L.`; `track solo` prints `Soloed t1.`; the
  `invalid_pan` error text is pinned by a snapshot.
- `ff track list --json` shows `pan`, `soloed` and `audible`; the text row is pinned.
- `ff commands --json` lists both commands; the command and help snapshots are updated and reviewed.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
tmp=$(mktemp -d)
"$ff" project new "$tmp/song.ffp"
"$ff" -p "$tmp/song.ffp" track add lead
"$ff" -p "$tmp/song.ffp" track add bass
"$ff" -p "$tmp/song.ffp" note add t1 C4 0 2
"$ff" -p "$tmp/song.ffp" note add t2 C3 0 2
"$ff" -p "$tmp/song.ffp" track pan t1 -0.3 | grep -qx 'Panned t1 to 30L.'
! "$ff" -p "$tmp/song.ffp" track pan t1 1.5
"$ff" -p "$tmp/song.ffp" track mute t2
"$ff" -p "$tmp/song.ffp" track solo t2 | grep -qx 'Soloed t2.'
"$ff" -p "$tmp/song.ffp" track list --json | jq -e '.tracks[0].pan == -0.3 and .tracks[0].audible == false and .tracks[1].soloed == true and .tracks[1].audible == true'
"$ff" -p "$tmp/song.ffp" measure --json | jq -e '.silent == false'
"$ff" -p "$tmp/song.ffp" track solo t2 off
"$ff" -p "$tmp/song.ffp" track pan t1 -1
"$ff" -p "$tmp/song.ffp" track list --json | jq -e '.tracks[1].audible == false'
rm -rf "$tmp"
```
