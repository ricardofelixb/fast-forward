# e04s04 — Hear audio clips

## 1. Story

As an agent that imported a loop, I run `ff render song.wav` and `ff measure --json` and the loop is in the mix,
at the right beat, looped and at its gain, resampled to the render rate; in a live session it plays the same.
When a file has gone missing, the project still opens, `ff status --json` lists it, and `ff render` fails with
`missing_audio` instead of quietly leaving the part out.

## 2. Type, risk, context

- Type: feature. Risk: P0 (audio thread). BCPs: 8.
- Depends on: e04s03.
- Shared reference: `specs/epics/e04-audio-clips-and-sampler/architecture.md` §3, §4, §6, §9, §10.

Accepted limits: audio plays at its own speed, so a tempo change moves where clips start but not how fast they
play; a clip that starts before the playhead on play or seek starts mid-file at the right frame, but with a 64-frame
fade-in; resampling of a new file happens on the session thread and can take a moment for long files, during
which the clip is silent; the waveform is not drawn yet (e04s06).

## 3. Context

The model holds audio clips since e04s02 and import copies files since e04s03. This story makes them sound. It
spans three crates, which is why it is the largest story:

- ff-dsp: `AudioPool` and an `AudioLane` per audio track in `TrackMixer` (`crates/ff-dsp/src/lib.rs:133`), fed
  where `patch.sample(frame)` is today (`lib.rs:205`), before the track gain. `Render::with_audio` and
  `Mixer::live_with` take the pool; the existing entry points keep their signatures with an empty pool, so the
  existing tests do not change (architecture.md §4). `live_changes(before, after, rate, pool)`
  (`crates/ff-dsp/src/mixer.rs:472`) sends `Change::Audio` (new arm of `enum Change`, `mixer.rs:137`).
- ff-engine: `AudioCache` in `media.rs` (decode once, resample per rate, reload when a file's time or length
  changes). `LiveEngine::update` (`crates/ff-engine/src/live.rs:505`) syncs the cache at the device rate before it
  diffs. `query.rs` `Measure`/`Render` (`query.rs:97`, `:117`) build a pool at the render rate from the project
  folder (`path.parent()`), check for missing references, and use `Render::with_audio`.
- `Status` (`crates/ff-engine/src/session.rs:23`) gains `missing_audio`.

Purpose of `live_changes` and the `Retired` path (`crates/ff-dsp/src/mixer.rs`): carry a project edit to the
audio thread as prebuilt data and return replaced data for dropping off the callback. Contract: no allocation,
free, lock or I/O in the callback; live output after an edit equals a fresh render from then on.

Files touched: `crates/ff-dsp/src/{lib.rs, audio.rs, mixer.rs, render.rs}`, `crates/ff-engine/src/{media.rs,
live.rs, query.rs, session.rs}`, `crates/ff-cli/src/output.rs` (status line), `crates/ff-ui/src/
transport_bar.rs` (status text), tests.

No new external packages.

### Dependents

- `TrackMixer::new`/`sample` and `Mixer::next_frame` in `crates/ff-dsp/src/lib.rs`. Tests: `crates/ff-dsp/tests/
  render.rs`, `clips.rs`, `measure.rs`, `effects.rs`, `factory_kit.rs` (all must pass unchanged).
- `live_changes` (two callers) and the callback. Tests: `crates/ff-engine/tests/live_edits.rs`, `live_clips.rs`,
  `transport.rs` (offline parity), `realtime.rs` (no allocation).
- `Render::build` quiet/tail logic (`crates/ff-dsp/src/render.rs:68`). Tests: `crates/ff-dsp/tests/render.rs`,
  `crates/ff-cli/tests/notes_to_wav.rs`, `measure.rs`.
- e05 overlap: `TrackMixer`, `Change`, `live_changes`, `Render::build`, `Status` (architecture.md §9). The lane
  output joins the patch output before any strip stage, so it rebases onto e05 in either order.

## 5. Requirements

#### ADDED: audio playback (`ff-dsp`)

- `AudioPool`, `AudioLane` and `Pass` as in architecture.md §4. Pass frames come from the clip's start, length and
  loop count at the mixer's seconds-per-beat; each pass plays file frames from `offset` on, silence past the
  file's end, gain `10^(gain_db/20)`, 64-frame linear fades at both ends of a pass (shorter when the pass is
  shorter than 128 frames).
- `TrackMixer::last_end` covers the last pass of an audio track; `ff render` without `--to` ends after it.
- `Change::Audio(index, Box<AudioLane>)`; the replaced lane returns through `Retired`. Seeking and looping the
  transport reposition the lane by binary search, without allocating.
- Muting and track volume apply to audio tracks as to note tracks.

#### ADDED: `AudioCache` and live sync (`ff-engine`)

- Keyed by stored reference; holds native `Pcm`, resampled copies per rate, and the file's modification time and
  length. `LiveEngine::update` decodes new or changed references at the device rate on the session thread, then
  calls `live_changes` with the pool. A file that fails to decode is treated as missing.

#### MODIFIED: `render`, `measure`

**Before:** render the notes of the project.

**After:** also render audio clips, resampled to the render rate (`--rate` 44100, 48000 or 96000). When any
referenced file is missing or unreadable, fail before rendering with `missing_audio` and the message and hint of
architecture.md §4, listing each file with the clip IDs that use it, in sorted order.

#### MODIFIED: `status`

**Before:** no audio fields.

**After:** `"missing_audio": [..]` sorted, empty when none (architecture.md §6). Text `ff status` prints
`missing audio: audio/kick.wav` lines when non-empty. The window's transport bar shows `missing audio: N file(s)`.
`clip list --json` rows of audio clips gain `"missing": bool`.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-dsp/tests/audio_lane.rs` (new, with `Pcm` built in the test):

- A one-second ramp at 48 kHz in a clip at beat 2, tempo 120, renders silence before 1 s and the ramp from 1 s,
  within the fade frames.
- `loops: 3` plays the ramp three times; a clip shorter than the file cuts it; `offset 0.25` starts a quarter in;
  `gain_db -6` halves the level within 1 %.
- An audio track muted renders silence; a track volume of -6 dB halves the level.
- `ff_dsp::render` of a project without audio tracks is bit-identical to the same render through
  `Render::with_audio` with an empty pool.
- A reference absent from the pool renders silence for that clip in `Mixer` (live behaviour).

Checked by tests in `crates/ff-engine/tests/audio_playback.rs` (new):

- A project with the FLAC fixture imported at beat 4 and looped twice: the live output from play equals the offline
  render over the same frames; seeking to beat 4.25 gives the offline frames from there after the fade.
- Rendering at 44100 and at 48000 Hz gives RMS within 0.2 dB, and the non-silent region starts at the same time
  within one millisecond.
- While playing, `clip move` and `audio import` of a second file change what is heard from then on, matching a fresh
  render.
- A clip whose file is deleted while the session runs: `ff status --json` lists it after the next edit or reload,
  the session keeps playing, and `query::execute` of `render` fails with `missing_audio` naming file and clip.

Checked by `crates/ff-engine/tests/realtime.rs` (new case): playing, seeking, looping and replacing the lane of an
audio track never allocates or frees in the callback.

Checked by tests in `crates/ff-cli/tests/audio.rs`:

- `ff -p song.ffp render out.wav` of an imported fixture writes a non-silent WAV; `ff -p song.ffp measure --json`
  reports a peak near -6 dBFS; with the file deleted both fail with `missing_audio`, and the text error is pinned by
  a snapshot. `ff -p song.ffp clip list --json` shows `"missing": true`.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=$PWD/target/debug/ff
fx=$PWD/crates/ff-engine/tests/fixtures
tmp=$(mktemp -d)
"$ff" project new "$tmp/song.ffp"
"$ff" -p "$tmp/song.ffp" audio import "$fx/tone-stereo.ogg" --start 1
"$ff" -p "$tmp/song.ffp" measure --json | jq -e '.peak_dbfs > -12 and .peak_dbfs < -1'
"$ff" -p "$tmp/song.ffp" render "$tmp/out.wav"
"$ff" audio info "$tmp/out.wav" --json | jq -e '.seconds > 1.0'
rm "$tmp/audio/tone-stereo.ogg"
! "$ff" -p "$tmp/song.ffp" render "$tmp/out2.wav"
"$ff" -p "$tmp/song.ffp" clip list --json | jq -e '.clips[0].missing == true'
rm -rf "$tmp"
```
