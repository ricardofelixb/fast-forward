# e03s07 — Point at a bar and a clip in the timeline

## 1. Story

As a person with the window open, I move a bar cursor along the timeline with the arrow keys or a click, zoom
and scroll the song, and jump the playhead to the cursor, so that I can point at a place and at a clip. The
clip under the cursor is outlined and named, which is what the later stories edit.

## 2. Type, risk, context

- Type: feature in the window. Risk: P1. BCPs: 5.
- Depends on: e03s06.
- Shared reference: `specs/epics/e03-clips-and-timeline/architecture.md` §6.

Accepted limits: the cursor points and seeks but edits nothing yet (keys in e03s08, mouse in e03s09); the view
does not follow the playhead during playback; one cursor for the whole timeline, its track is the selected
(armed) track; the cursor moves in whole bars.

## 3. Context

After e03s06 the timeline draws clips from bar 1 at a fixed scale and can take focus. This story adds
`crates/ff-ui/src/timeline/input.rs`: the bar cursor, zoom and scroll, seek, and the click. The piano roll's
`piano_roll/input.rs` is the model: an input function that takes the pane's `egui::Response` and returns at
most one command for `App` to send.

Purpose of the code it changes, and who calls it:

- `timeline::Timeline` holds view state only (cursor bar, zoom, scroll). `App::keys` calls its key handler when
  the timeline has focus, before the global keys; `App::body` calls its pointer handler with the pane's
  response. Contract: the *chosen clip* is computed each frame from the cursor and the fresh snapshot (the clip
  on the selected track whose span contains the cursor's beat) and is never stored, so an agent's edit cannot
  leave it stale.
- `timeline/view.rs` gains the hit test that e03s09 also uses.

Files touched: `crates/ff-ui/src/{app.rs, keys.rs, track_list.rs}`, `crates/ff-ui/src/timeline.rs`,
`crates/ff-ui/src/timeline/{view.rs, paint.rs}`, new `crates/ff-ui/src/timeline/input.rs`, new
`crates/ff-ui/tests/timeline_cursor.rs`, `crates/ff-ui/tests/timeline_view.rs`, `README.md`.

No new external packages.

### Dependents (from the impact map)

- `crates/ff-ui/src/app.rs:377–434` (key routing by focus): Left, Right, `P`, Ctrl+= and Ctrl+- are taken by
  the timeline only while it has focus. The piano roll uses the same keys only while it has focus
  (`crates/ff-ui/src/piano_roll/input.rs:109–188`); `crates/ff-ui/tests/piano_roll_keys.rs` passes unchanged.
- `crates/ff-ui/src/keys.rs`: the help overlay is built from the key tables, and `shortcut_commands()` lists
  every command a shortcut sends (`crates/ff-ui/tests/shell.rs` checks each is in the registry). `seek` is
  already there. A parallel branch may reshape these tables; add the timeline's rows in the shape they have
  when this story starts.
- The prompt, the quit question, an overlay, the help and a pending patch question disable the roll's input
  (`enabled` in `App::body`, `crates/ff-ui/src/app.rs:275–283`). The timeline's input is disabled under the
  same conditions.
- Untested per the impact map: pointer handling in any pane other than the piano roll. The click and wheel
  here are covered by `tests/timeline_cursor.rs`.
- e02 uses key `B`. No timeline key is `B`.

## 5. Requirements

#### ADDED: Bar cursor and chosen clip (`ff-ui`)

**Before:** the timeline has no cursor.

**After:** the timeline has a cursor: a bar, on the selected track. It is drawn as a one-bar outline in that
track's lane. The clip on that track whose span contains the cursor's beat is the chosen clip and has the
accent outline. The header row above the track list shows the cursor: `bar 5` on empty timeline, `bar 5  c2` on
a clip, `bar 5  c2 ×4` on a looped one.

#### ADDED: Keys and pointer (`ff-ui`, `timeline/input.rs`)

**Before:** with the timeline focused only the global keys act.

**After:** with the timeline focused:

| Input | Does |
| --- | --- |
| Left / Right | Cursor one bar back / on, never before bar 1; the view scrolls just enough to show it |
| Up / Down, K / J | Previous / next track, as everywhere (`track arm`); the cursor keeps its bar |
| Ctrl+= / Ctrl+- | Zoom in / out by a factor of two, from 1/4 to 8 cells per beat, keeping the cursor's bar at the same x |
| P | `seek` to the cursor's beat |
| Click in a lane | Focus the timeline, `track arm` that track, cursor to the clicked bar |
| Click on the ruler | `seek` to the clicked bar's start |
| Wheel / Ctrl+wheel | Scroll time / zoom at the pointer |

When bars are narrower than their number the ruler numbers every second, fourth or eighth bar. The help overlay
and the README's key table list these keys.

#### ADDED: Hit test (`ff-ui`, `timeline/view.rs`)

**Before:** none.

**After:** a pure function tells what is at a point: the ruler and its bar; or a lane index and beat, and when
a clip's span is there, the clip and whether the point is in its body or within half a cell of its right edge.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests on the geometry (`crates/ff-ui/tests/timeline_view.rs`):

- A point within half a cell of the end of a clip's span reports the right edge; a point in its middle reports
  the body; a point right of every clip reports the empty lane and its beat; a point in the top row reports the
  ruler and the bar.
- Zooming in twice with the cursor on bar 9 leaves bar 9 at the same x. Zoom stops at 1/4 and at 8.
- Showing a bar left of the view scrolls to its start, a bar right of the view scrolls so the bar ends at the
  right edge, and a visible bar changes nothing.

Checked with `egui_kittest` and a real session (`crates/ff-ui/tests/timeline_cursor.rs`):

- With the timeline focused the header reads `bar 1`. Right twice then `P` puts the session's position at
  beat 8 and the header reads `bar 3`. Left three times leaves `bar 1`.
- With a clip `c1` at beats 8 to 12 looped twice, the header reads `bar 3  c1 ×2` on bar 3 and on bar 4, and
  `bar 5` on bar 5. One more shape with the accent outline is painted while the cursor is on the clip.
- Down arms the second track; the cursor outline is then on the second lane and the header keeps its bar.
- Right pressed two hundred times leaves the cursor outline inside the pane.
- A click in the second lane at bar 3 focuses the timeline, arms `t2`, and the header reads `bar 3`. A click
  on the ruler at bar 5 seeks to beat 16 and arms nothing.
- When a second handle removes the clip under the cursor, the next frame's header shows the bar alone.
- While the `:` prompt is open, Right and a click in a lane change nothing.
- None of these adds an undo step.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo test -p ff-ui --locked --test timeline_cursor --test timeline_view --test timeline --test shell \
  --test piano_roll_keys
```
