# e03s10 — The piano roll edits one clip

## 1. Story

As a person arranging a song, I put the timeline's cursor on a clip and the piano roll below shows that clip's
notes and nothing else, with the clip's bars lit and the rest dimmed, so that I edit one phrase at a time and
never change a neighbor by accident. On an empty bar the roll is an empty grid, and the first note I enter makes
the clip.

## 2. Type, risk, context

- Type: change to the piano roll. Risk: P1. BCPs: 5.
- Depends on: e03s07. (It does not need e03s08 or e03s09; tests place the cursor with the keys of e03s07 and
  make clips with commands.)
- Shared reference: `specs/epics/e03-clips-and-timeline/architecture.md` §2, §6.

Accepted limits: the roll keeps one view per track (zoom, grid and pitch scroll are shared by the track's
clips), not one per clip; the repeats of a looped clip are not drawn as ghost notes, the roll shows the first
pass; notes recorded from a MIDI keyboard into another clip do not switch the roll to that clip; notes cannot be
dragged or moved from one clip into another (use `clip copy`, or remove and add).

## 3. Context

Since e03s01 the piano roll draws `Track::notes()`, all notes of the selected track across its clips
(`crates/ff-ui/src/piano_roll.rs:89–134`), and since e03s07 the timeline has a cursor that names a clip: the
clip on the selected track whose span contains the cursor's beat. This story passes that clip to the roll.

Purpose of the code it changes, and who calls it:

- `Roll::show` and `Roll::key` (`crates/ff-ui/src/piano_roll.rs`) are called by `App::body` and `App::keys` each
  frame with the selected track. They gain the chosen clip, or the cursor's bar when there is none. Contract:
  every edit is a `note …` command sent through the session; the roll holds view state only.
- `Editor` (`piano_roll/input.rs`) keeps cursor, selection and drag. Its edits stay the v1 note commands: `note
  add <track> …` lands in the chosen clip because the roll's cursor cannot leave the range that the placement
  rule (architecture.md §2) assigns to that clip.

Files touched: `crates/ff-ui/src/{app.rs, piano_roll.rs}`, `crates/ff-ui/src/piano_roll/{input.rs, view.rs,
paint.rs}`, `crates/ff-ui/src/timeline.rs` (it exposes the chosen clip and the cursor's bar), new
`crates/ff-ui/tests/piano_roll_clip.rs`, existing `crates/ff-ui/tests/piano_roll*.rs` where they need one clip,
`README.md`.

No new external packages.

### Dependents (from the impact map)

- `crates/ff-ui/src/piano_roll.rs:25–69, 89–134` (editor per track, sync of the selection, draw),
  `crates/ff-ui/src/piano_roll/input.rs:109–188, 208–258, 314–354, 412–478` (keys, changes, pointer, drag
  finish), `crates/ff-ui/src/piano_roll/view.rs:105–130, 146–159`, `crates/ff-ui/src/piano_roll/paint.rs:13–97`,
  `crates/ff-ui/src/app.rs:393–402, 521–540` (keys to the roll, `apply_roll`).
- Tests that must keep their meaning: `crates/ff-ui/tests/piano_roll.rs:12`, `piano_roll_view.rs:9, 32`,
  `piano_roll_keys.rs:13, 58, 114, 151`, `piano_roll_mouse.rs:39, 77, 116, 145, 188`,
  `piano_roll_speed.rs:14–30`. They work on one track from beat 0 with the timeline's cursor on bar 1. Where a
  test's notes would fall into several clips under the placement rule, it first makes one clip that covers them
  with `clip add`. The first test of `piano_roll_keys.rs` (Enter on an empty track, then Shift+Up moves the new
  note) passes unchanged: the note creates clip `c1` under the cursor and stays selected.
- Untested per the impact map: none of the roll's code is without a test today; the new filter by clip is
  covered by `tests/piano_roll_clip.rs`.

## 5. Requirements

#### MODIFIED: What the roll shows (`ff-ui`)

**Before:** all notes of the selected track.

**After:** the notes of the chosen clip. The beats of the clip's window (`start` to `start + length`) have the
normal background and every other beat is dimmed. When the chosen clip changes, or its start changes, the view
scrolls so the clip's start is at the left edge, and the roll's cursor moves to the clip's start if it is
outside the clip's range (below). The ruler keeps song bars and beats, the same numbers as the timeline. While
the playhead is in a repeat of the chosen clip it is drawn at the same place in the first pass. With no clip
under the timeline's cursor the roll is an empty grid at the cursor's bar.

#### MODIFIED: Where the roll's cursor and edits can go (`ff-ui`)

**Before:** the cursor moves over the whole track from beat 0.

**After:** the cursor stays in the chosen clip's *range*: from the clip's start to the end of its window for a
looped clip; for a clip that is not looped, to one bar past its end or to the start of the next clip if that is
earlier, so a phrase can be written past the end and the clip grows by the placement rule. With no clip the
range is the timeline cursor's bar, cut at the next clip. Enter adds with `note add <track> …` as before; the
note lands in the chosen clip, or makes or extends a clip under the timeline's cursor, and is selected.
Ctrl+A selects the chosen clip's notes. A selection holds only notes of the chosen clip. A key move or a drag
that would put a selected note's start before the clip's start sends nothing; past the end the session decides
(the clip grows, or the `outside_clip` message shows in the status line). Double-click, box select, resize,
velocity, remove, grid, zoom, `P` and Shift+L work as before on the shown notes.

#### MODIFIED: Documents

**Before:** the README says the piano roll edits the selected track.

**After:** it says the roll edits the clip under the timeline's cursor, and how to start a clip from an empty
bar.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests on the roll's geometry (in `crates/ff-ui/tests/piano_roll_view.rs`):

- For a clip at 0–4 with `loops` 2, a position of beat 5 maps to a playhead at beat 1; a position of beat 9 is
  outside the span and maps to itself.
- The range of a clip at 0–4 that is not looped, with the next clip at 8, is 0 to 8; with the next clip at 6 it
  is 0 to 6; looped, it is 0 to 4.

Checked with `egui_kittest` and a real session (`crates/ff-ui/tests/piano_roll_clip.rs`), on one track with
`c1` at 0–4 holding two notes and `c2` at 8–12 holding three:

- With the timeline's cursor on bar 1 the roll paints two notes; on bar 3, three; on bar 2, none.
- With `c2` chosen and the roll focused, Enter adds a note that starts at beat 8 and is in `c2`.
- With `c1` chosen, Right pressed a hundred times and then Enter adds a note that is in `c1` and starts before
  beat 8, and `c1` then ends at beat 8. Left pressed a hundred times leaves the cursor at beat 0.
- With `c1` looped twice, Right a hundred times and Enter adds a note that starts before beat 4, and `c1` keeps
  its length.
- Ctrl+A then Delete in `c1` removes its two notes in one undo step and `c2` still has three.
- With a note at the start of `c2` selected, Shift+Left adds no undo step and the note keeps its start.
- With the timeline's cursor on bar 2 (no clip), Enter in the roll adds a note at beat 4; it is in `c1`, which
  now ends at beat 8, and the roll paints three notes. On a track with no clips, Enter makes clip 0–4 with the
  note in it, selected.
- When a second handle runs `clip remove c1` while `c1` is chosen, the next frame paints no notes and a
  following Enter adds a note in a new clip.
- When a second handle runs `clip move c2 16` while the timeline's cursor is on bar 5 (beat 16), the roll
  paints the three notes of `c2` and its first visible beat is 16.
- Every test in `crates/ff-ui/tests/piano_roll*.rs` passes; `piano_roll_speed.rs` holds 5 000 notes in one clip
  and stays under 4 ms a frame.

Checked by hand on this machine:

- `omarchy agent look app --out /tmp/ff-roll-clip.png -- target/debug/ff open --no-audio --no-midi song.ffp`
  with a clip on bars 3 and 4 chosen: the roll starts at bar 3, bars 3 and 4 are lit, the rest is dimmed, and
  the dimming follows the theme.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo test -p ff-ui --locked --test piano_roll_clip --test piano_roll --test piano_roll_keys \
  --test piano_roll_mouse --test piano_roll_view
cargo test -p ff-ui --locked --release --test piano_roll_speed
```
