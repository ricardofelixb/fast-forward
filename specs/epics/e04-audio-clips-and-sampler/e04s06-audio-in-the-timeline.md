# e04s06 — Audio clips in the timeline

## 1. Story

As a player at the window, I see each audio clip's waveform in the timeline, add an audio track with `Shift+A`,
import with `O` or by dropping files on a lane, trim the start by dragging the clip's left edge or with
`Alt+Shift+Left/Right`, and change gain with `G` or `Ctrl`+wheel, so that every audio command I can run with `ff`
I can also do from the keyboard and the mouse.

## 2. Type, risk, context

- Type: feature. Risk: P1. BCPs: 8.
- Depends on: e04s04 (missing state, cache), e04s05 (`audio offset`, `audio gain`).
- Can run in parallel with e04s07 and e04s08 (different files: ff-ui timeline against ff-dsp and ff-core blocks).
- Shared reference: `specs/epics/e04-audio-clips-and-sampler/architecture.md` §3 (`Peaks`), §8, §9.

Accepted limits: waveforms are mono min/max outlines at one resolution (no zoom-dependent detail beyond 256
frames per peak); no file dialog (the prompt takes a path, drag and drop is the mouse route); a left-edge trim moves
by bars with the key and by the grid with the mouse; the right edge, move, copy and loop gestures are the e03 ones
unchanged.

## 3. Context

The timeline (`crates/ff-ui/src/timeline.rs`, `timeline/{input.rs, paint.rs, view.rs}`) draws clips and turns
keys, drags and wheel moves into registry commands (`TimelineAction`). This story teaches it the audio clip. The
waveform needs peaks, which come from the engine's `AudioCache` (e04s04): `Peaks` are computed once per reference
at decode time (`media::peaks(&Pcm) -> Peaks`, 256 native frames per peak, min/max as `i8`) and served to the window
through `SessionHandle::peaks(file: &str) -> Option<Arc<Peaks>>` in `crates/ff-engine/src/session.rs`.

Every gesture ends in one registry command or one batch, so it is one undo step and an agent sees the same edit
through `ff state`.

Files touched: `crates/ff-engine/src/{media.rs, session.rs}` (peaks), `crates/ff-ui/src/{timeline.rs,
timeline/input.rs, timeline/paint.rs, keys.rs, app.rs, theme.rs, transport_bar.rs}`, `crates/ff-ui/tests/`.

No new external packages.

### Dependents

- `crates/ff-ui/src/keys.rs` `timeline_pressed` (`keys.rs:402`) and `shortcut_commands()`. Tests:
  `crates/ff-ui/tests/timeline_keys.rs`, `crates/ff-core/tests/registry.rs` (every shortcut command is registered).
- `crates/ff-ui/src/timeline/input.rs` drag state and `wheel` (`input.rs:364`; plain wheel scrolls, `Ctrl+=/-`
  zooms). Tests: `crates/ff-ui/tests/timeline_mouse.rs`, `timeline_view.rs`, `timeline_speed.rs`.
- `crates/ff-ui/src/timeline/paint.rs`. Tests: `crates/ff-ui/tests/timeline.rs` (rendered rows).
- e05 adds track-focus keys `X`, `S`, `0`, `[`/`]` and a mixer drawer in `keys.rs` and `app.rs`; no shared key
  (architecture.md §9).

## 5. Requirements

#### ADDED: waveform and missing marker

- An audio clip is filled with the track colour at low alpha and the waveform drawn as vertical min/max lines from
  its `Peaks`, scaled by the clip gain, starting at the offset, repeated per pass; the label is the file stem. A
  missing file (in `Status::missing_audio`) draws a hatched clip labelled `missing` in the theme's error colour.
- Peaks the window has not received yet draw the clip without a waveform; nothing blocks the paint.

#### ADDED: keys (timeline focus)

- `Shift+A`: `track add --audio`. `O`: opens the prompt with `audio import --track <selected audio track> --start
  <cursor beat> ` (without `--track` when the selected track is a note track). `G` on an audio clip: opens the prompt
  with `audio gain <clip> <current gain>`. `Alt+Shift+Left/Right` on an audio clip: one batch of `clip move`,
  `clip length` and `audio offset` moving the left edge one bar (refused at offset 0 or a one-bar clip, with the
  status message the e03 resize uses).
- `Enter` on an audio clip shows the status message `c3 is an audio clip.` instead of opening the piano roll.
- Each key appears in the help overlay (`?`) and in `keys::shortcut_commands()`.
- The new bindings match modifiers exactly, so the existing `A`, `Alt+arrows` and `Shift+arrows` keep their
  meaning; `timeline_keys.rs` gains a case for each pair.

#### ADDED: mouse

- Dropping files on a lane imports each at the bar under the pointer, one after another along the timeline: onto
  that track when it is an audio track, otherwise each onto a new audio track. Errors show in the status line.
- Dragging an audio clip's left edge (the same 6-px grab zone as the right edge) previews and then sends the batch
  above with the grid-snapped delta.
- `Ctrl`+wheel over an audio clip steps its gain by 1 dB per notch (one `audio gain` per notch, clamped to the
  range).

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-ui/tests/timeline_audio.rs` (new, `egui_kittest` like `timeline_mouse.rs`, with a
session on a temp project holding an imported fixture):

- The audio clip paints waveform line shapes whose count matches its width; after the file is deleted and the
  status updates, it paints the `missing` label and no waveform.
- `Shift+A` adds an audio track; `O` opens the prompt with the expected prefix for an audio and a note track;
  `G` opens `audio gain c1 0`.
- `Alt+Shift+Right` on a two-bar clip at bar 1 gives start bar 2, length one bar and offset of one bar in seconds,
  and one `undo` restores all three; `Alt+Shift+Left` at offset 0 is refused.
- `Enter` on an audio clip leaves the piano roll closed and sets the status message.
- A simulated drop (`RawInput::dropped_files`) of two fixtures on an empty lane adds two audio tracks; on an audio
  lane at bar 3 adds clips from bar 3 on that track.
- Dragging the left edge by one bar sends the same batch as the key; `Ctrl`+wheel up twice gives `gain_db` 2.

Checked by `crates/ff-ui/tests/timeline_keys.rs` and `crates/ff-core/tests/registry.rs`: the new shortcuts are
listed and their commands exist.

Checked by tests in `crates/ff-engine/tests/media.rs`: `peaks` of the stereo fixture has
`ceil(frames / 256)` entries and maximum near 64 (-6 dBFS of 127).

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo nextest run -p ff-ui --locked -E 'binary(timeline_audio) | binary(timeline_keys) | binary(timeline_mouse)'
cargo nextest run -p ff-engine --locked -E 'binary(media)'
```
