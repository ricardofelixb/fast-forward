# e03s09 — Arrange clips with the mouse

## 1. Story

As a person with a mouse, I double-click an empty bar to add a clip, drag a clip to another bar or another
track, drag its right edge to make it longer or shorter, and right-click it to remove it, so that arranging by
hand is as direct as in the piano roll. A drag shows where the clip will land and sends one command when I let
go.

## 2. Type, risk, context

- Type: feature in the window. Risk: P2. BCPs: 5.
- Depends on: e03s08.
- Shared reference: `specs/epics/e03-clips-and-timeline/architecture.md` §5, §6.

Accepted limits: no copy by dragging with a modifier (use `D`); no drag of the left edge; no loop count by
dragging (use `,` and `.`); no drag on the ruler to set the song loop (Shift+L on a clip, or the piano roll's
ruler); one clip per drag; a drag does not scroll the view when it reaches the pane's edge.

## 3. Context

After e03s08 the timeline is complete from the keyboard, and since e03s07 a click places the cursor and
`timeline/view.rs` tells what is at a point (lane, beat, clip body or right edge). The piano roll already has
this gesture set for notes (`crates/ff-ui/src/piano_roll/input.rs:314–478`: a `Drag` with a preview, one
command at release, Esc cancels, double-click adds, right-click removes), tested in
`crates/ff-ui/tests/piano_roll_mouse.rs`. This story gives clips the same gestures with the same rules.

Purpose of the code it changes, and who calls it: `timeline/input.rs` gains `pointer`, called by the timeline
pane each frame with its `egui::Response`. Contract: while a drag is in progress nothing is sent; at release
exactly one command, or none when the clip did not move, the drop is not allowed, or Esc was pressed.

Files touched: `crates/ff-ui/src/timeline/{input.rs, paint.rs, view.rs}`, `crates/ff-ui/src/timeline.rs`, new
`crates/ff-ui/tests/timeline_mouse.rs`, `README.md`.

No new external packages.

### Dependents (from the impact map)

- `crates/ff-ui/src/timeline/input.rs` from e03s07 and e03s08: the click of e03s07 (arm, cursor, focus) must
  still work, and a press that becomes a drag must not also count as a click. `crates/ff-ui/tests/timeline_cursor.rs`
  and `tests/timeline_keys.rs` pass unchanged.
- Untested per the impact map: pointer handling in any pane other than the piano roll. Everything here is new
  and covered by `tests/timeline_mouse.rs`.
- The patch panel's pending question and the prompt disable the roll's input (`enabled` in `App::body`,
  `crates/ff-ui/src/app.rs:275–283`). The timeline's pointer input is disabled under the same conditions.

## 5. Requirements

#### ADDED: Mouse gestures on clips (`ff-ui`)

**Before:** a click in a lane arms the track and places the cursor; a click on the ruler seeks.

**After:** in addition:

| Gesture | Sends | Notes |
| --- | --- | --- |
| Double-click on an empty bar | `track arm` if needed, then `clip add <track> <bar start> 4` | cursor on the new clip |
| Double-click on a clip | nothing | cursor on the clip, focus to the piano roll |
| Drag a clip's body | `clip move <clip> <start> [--track <track>]` at release | start snaps to bars, to beats with Alt; the target lane is the one under the pointer |
| Drag a clip's right edge | `clip length <clip> <length>` at release | snaps the same way; never less than one snap step |
| Right-click a clip | `clip remove <clip>` | as right-click removes a note in the piano roll |
| Esc during a drag | nothing | the drag ends, the clip stays |

During a drag the clip's new place is drawn as an accent outline and the clip itself stays where it is. When
the new span would overlap another clip on the target track, or start before beat 0, the outline is drawn in
the palette's muted color and releasing sends nothing. A release at the original place sends nothing. After a
move the cursor is on the moved clip and its track is armed. Each gesture that sends is one undo step. The
pointer over a right edge shows the horizontal resize cursor.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked with `egui_kittest` and a real session (`crates/ff-ui/tests/timeline_mouse.rs`), with pointer events
built as in `tests/piano_roll_mouse.rs` and positions taken from the timeline's geometry:

- A double-click in lane 2 at bar 3 arms `t2` and adds a clip at beats 8 to 12 on it. A double-click on that
  clip adds nothing and focuses the piano roll.
- Dragging `c1` (0–4) by two bars: while the button is down the project is unchanged and one outline is painted
  at 8–12; at release the clip is at 8–12 and its notes moved by 8 beats, in one undo step.
- The same drag ended with Esc, or brought back to its origin before release, changes nothing and adds no undo
  step.
- Dragging `c1` from lane 1 to lane 2 moves it to `t2` at the same start and arms `t2`.
- Dragging `c1` onto the span of `c2` paints the outline in the muted color and release changes nothing.
- With Alt held, at zoom 8 cells to a beat, a drag of 1.2 beats lands the clip one beat on.
- Dragging the right edge of `c1` (0–4) to bar 3 makes its length 8. Dragging it left past its start leaves a
  length of 4.
- Dragging the right edge left past a note shows the `clip_too_short` message and changes nothing.
- A right-click on `c1` removes it; a right-click on an empty bar changes nothing.
- A plain click on a clip still only arms the track and places the cursor.
- While the `:` prompt is open, a double-click in a lane adds nothing.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo test -p ff-ui --locked --test timeline_mouse --test timeline_cursor --test timeline_keys
```
