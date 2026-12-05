# e03s06 — A timeline that shows the arrangement

## 1. Story

As a person with the window open, I see every track's clips as blocks along a bar ruler, right beside the track
list, with the playhead running over them, so that I can see how the song is laid out. When an agent adds, moves
or loops a clip, the block appears or changes in the next frame.

## 2. Type, risk, context

- Type: feature in the window. Risk: P1. BCPs: 5.
- Depends on: e03s04.
- Shared reference: `specs/epics/e03-clips-and-timeline/architecture.md` §6.

Accepted limits: the timeline is read-only in this story and has no cursor, zoom or scroll along time (e03s07),
so it shows the song from bar 1 at one character cell per beat; it shows blocks, not the notes inside them (a
lane is one text row high; the piano roll shows notes); the piano roll still shows the whole selected track
until e03s10; the arrangement is eight lanes high and not resizable.

## 3. Context

The window is `crates/ff-ui/src/app.rs`: a left panel with the track list (`track_list::draw`), an optional
right panel with the patch, and the piano roll in the middle (`App::body`, lines 235–291). Focus is
`Focus::{Tracks, Roll, Patch}` and Tab cycles it (lines 377–384). This story moves the track list into a top
pane, puts the timeline beside it on the same rows, leaves the piano roll below, and adds `Focus::Timeline`.

Purpose of the code it changes, and who calls it:

- `App::body` lays out the panes each frame; `App::keys` routes keys by focus. Contract: nothing changes the
  project except `SessionHandle::execute`; a pane draws from the project snapshot of this frame.
- `track_list::draw` returns the clicked track ID. It gains a header row (so rows line up with lanes) and a row
  scroll shared with the lanes.

The timeline follows the piano roll's module shape (`crates/ff-ui/src/piano_roll.rs` with
`piano_roll/{view.rs, paint.rs, input.rs}`): `view.rs` is pure geometry, `paint.rs` turns the snapshot into
shapes. `input.rs` arrives in e03s07.

Files touched: `crates/ff-ui/src/{lib.rs, app.rs, track_list.rs}`, new `crates/ff-ui/src/timeline.rs` and
`crates/ff-ui/src/timeline/{view.rs, paint.rs}`, new `crates/ff-ui/tests/{timeline_view.rs, timeline.rs,
timeline_speed.rs}`, `crates/ff-ui/tests/fixtures/roll.rs`, the piano roll tests where they move focus or rely
on the roll's place, `README.md`.

No new external packages.

### Dependents (from the impact map)

- `crates/ff-ui/src/track_list.rs:4–24` and `crates/ff-ui/src/app.rs:235–291, 377–434, 393–402, 521–540`.
  Test: `crates/ff-ui/tests/shell.rs:22–53` (track rows by label, Down arms, `M` mutes) must pass unchanged.
- Untested today and changed here: a click on a track row, and the layout of any pane above the roll. The new
  `tests/timeline.rs` covers the row click.
- The piano roll tests reach the roll with one Tab (`crates/ff-ui/tests/piano_roll.rs`, `piano_roll_keys.rs`,
  `piano_roll_mouse.rs`, `piano_roll_view.rs`, `piano_roll_speed.rs`). With Timeline between Tracks and Roll
  that is two. `tests/fixtures/roll.rs` gains one helper that focuses the roll, and those tests use it. The
  mouse tests take the roll's rectangle from the frame, not from fixed coordinates.
- The help overlay's text says "Tab  Focus next visible panel" (`crates/ff-ui/src/keys.rs`); it stays true.

## 5. Requirements

#### ADDED: Arrangement pane (`ff-ui`)

**Before:** the track list fills the left side from top to bottom.

**After:** a top pane holds the track list (36 characters wide, as now) and the timeline to its right. It is a
header row plus eight rows high. Row *n* of the list and lane *n* of the timeline are on the same line. With
more than eight tracks both scroll together, and the selected track is always in view. The piano roll fills the
space below; the patch panel stays on the right at full height. Tab goes Tracks → Timeline → Roll → Patch (when
shown) → Tracks, and the focused pane has the accent outline. With the timeline focused the global keys work
as with the track list focused.

#### ADDED: Timeline geometry (`ff-ui`, `timeline/view.rs`)

**Before:** none.

**After:** a view with cells per beat (1) and a scroll in beats (0), and pure functions for the x of a beat,
the beat at an x, the bar of a beat, and a clip's rectangles, one per pass, cut to the visible beats.

#### ADDED: Timeline drawing (`ff-ui`, `timeline/paint.rs`)

**Before:** none.

**After:** a ruler row with bar numbers from 1 (bar 1 starts at beat 0) and a tick per bar. Each clip is a
sharp-cornered rectangle from `start` to `start + length` in its track's lane, filled with the palette's note
color; its repeats follow at a dimmer fill with a divider at each pass. The label is the clip ID, and `×4` for a
looped clip, drawn only when it fits. The song loop region is a band on the ruler and the playhead a vertical
line over ruler and lanes. Every color comes from `Palette`; nothing is rounded. Clips outside the visible
beats or rows are not painted.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests on the geometry (`crates/ff-ui/tests/timeline_view.rs`, no window):

- At one cell per beat with 8-pixel cells, beat 16 is 128 pixels right of beat 0; the beat at that x is 16; its
  bar is the fifth.
- A clip from beat 4, length 4, loops 3 gives three rectangles, 4–8, 8–12 and 12–16, and only the first is
  marked as the first pass.
- A clip that ends left of the view or starts right of it gives no rectangle; one that crosses the right edge
  is cut there.

Checked with `egui_kittest` and a real session (`crates/ff-ui/tests/timeline.rs`):

- With two tracks and three clips, three clip blocks are painted, each on its own track's line. A fourth clip
  added by a second handle with `clip add` is painted in the next frame, with nothing pressed.
- A clip with `loops` 4 paints four rectangles and spans four times its length.
- After `clip move` from a second handle the block is painted at the new place and not at the old one.
- Tab from the track list focuses the timeline, again the roll, again the track list (patch hidden).
- With the timeline focused, Down arms the second track and `M` mutes it.
- A click on a track row still arms that track and focuses the track list.
- With ten tracks, pressing Down nine times keeps the armed track's row and its lane painted inside the pane.
- Every existing `ff-ui` test passes; the piano roll tests changed only in how they focus and find the roll.

Checked by a timing test (`crates/ff-ui/tests/timeline_speed.rs`, in the style of `piano_roll_speed.rs`):

- With 32 tracks of 64 clips each, the median of nine frames is under 4 ms.

Checked by hand on this machine:

- `omarchy agent look app --out /tmp/ff-timeline.png -- target/debug/ff open --no-audio --no-midi song.ffp`
  with a project of three tracks and looped clips: lanes line up with the track rows, corners are sharp, text
  sits on the character grid, and the colors follow the theme in a dark and a light Omarchy theme.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo test -p ff-ui --locked --test timeline_view --test timeline --test shell
cargo test -p ff-ui --locked --release --test timeline_speed --test piano_roll_speed
```
