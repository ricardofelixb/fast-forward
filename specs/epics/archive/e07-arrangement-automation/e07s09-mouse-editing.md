# e07s09 — Edit breakpoints with the mouse

## 1. Story

As a musician, in automation mode I click the envelope to add a breakpoint, drag it where I want while I see
where it will land, and right-click it away, so that drawing a fade feels like it does in Live.

## 2. Type, risk, context

- Type: feature (input). Risk: P2. BCPs: 5.
- Depends on: e07s08 (the automation cursor and the point at the cursor), e07s07 (geometry).
- Shared reference: `scope.yaml`, `ableton-reference.md` rows 7–11 (what matches and what is adapted).

Accepted limits: a plain click on a breakpoint selects it and right-click removes it (Live removes on click);
Alt snaps to beats instead of switching the snap off; a breakpoint cannot be dragged past its neighbours or to
another track; there is no curve drag, Draw Mode or range selection; mouse gestures are checked by tests, not
in a screenshot scene, since scenes have no mouse.

## 3. Context

`View::hit_test` (`crates/ff-ui/src/timeline/view.rs:71`) turns a pointer position into a ruler or lane hit;
`Timeline::pointer` (`crates/ff-ui/src/timeline/input.rs`) handles clicks and a `Drag` with a preview that
commits one command on release, cancels on Esc, and snaps to bars or, with Alt, to beats. Right-click removes a
clip. In the mode, since e07s07, clips do not react.

Purpose and contract of the envelope hit: in the mode a pointer position in a track row is a point (within
4 px of a point's centre on both axes), the line (within 4 px above or below the envelope, and not a point), or
empty. Contract: points win over the line; the hit uses the same geometry function as the paint, on the row's
shown target; rows of other tracks are hit by their own shown target.

Files touched: `crates/ff-ui/src/{timeline/automation.rs, timeline/input.rs, timeline/paint.rs, keys/help.rs}`,
`crates/ff-ui/tests/automation_mouse.rs (new)`, `README.md`.

No new external packages.

### Dependents

- Headers, hit tests and paint share the row height and visible slice (`crates/ff-ui/src/app.rs:457`); the
  envelope hit runs inside the existing lane hit and adds no row.
- The mixer's drags preview locally and commit on release (`crates/ff-ui/src/mixer_view/controls.rs:99`,
  covered by `crates/ff-ui/tests/mixer_mouse.rs:69`); the breakpoint drag follows the same shape: no command
  until release, so one undo step and no flood of live changes.
- `crates/ff-ui/tests/timeline_mouse.rs` (double-click adds a bar, plain click arms and points, right-click
  removes clips, drags, Esc) and `timeline_cursor.rs` (ruler click seeks, wheel scroll and zoom) run with the
  mode off and stay green. In the mode the ruler and the wheel behave as they do out of it.
- `TIMELINE_POINTER` rows in `crates/ff-ui/src/keys/help.rs` list pointer gestures; e08 edits the piano-roll
  rows of the same file.
- Untested before this story: pointer editing of points.

## 5. Requirements

#### ADDED: Pointer gestures in automation mode

- **Click on the line** adds a point at the pointer's beat, snapped to the bar (to the beat with Alt), with
  the envelope's value at that beat. `automation set`. The track is armed and the cursor moves there.
- **Double-click on empty space** in a row adds a point at the snapped beat with the value at the pointer's
  height. It never adds a clip in the mode.
- **Click on a point** arms the track and puts the cursor on it; it edits nothing.
- **Right-click on a point** removes it. `automation remove`. Right-click elsewhere does nothing.
- **Drag a point** moves it: its beat follows the pointer snapped to the bar (beat with Alt), held between
  beat 0, one tick after the previous point and one tick before the next; its value follows the pointer's
  height, rounded to 0.1 dB or 1 Hz and held in the target's range. With Shift held the value moves one tenth
  as far per pixel. While dragging, the envelope is drawn through the preview position and the readout shows
  the preview's value. On release one `automation move` is sent with the flags that changed; released where it
  started, none. Esc cancels.
- **Hover** over a point shows that point's value in the row's readout.
- **Single click on empty space** arms the track and moves the cursor to the snapped beat, as out of the mode.
- A snapped beat that already holds another point adds nothing and is refused as the timeline refuses today.
- Gestures on an unresolved shown target, or while the prompt or the quit question is open, do nothing.
- A track with no lane has its base-value line as the line: a click on it creates the lane's first point.

#### MODIFIED: Help and documents

**Before:** the pointer rows describe clip gestures only.

**After:** the help overlay and README.md add "Envelope click: add point", "Point drag: move", "Point
right-click: remove" under Automation.

## 17. Acceptance

The targeted tests below pass and the pull request's full `ci` check is green.

Checked by tests in `crates/ff-ui/tests/automation_mouse.rs` (new), using the kittest fixture and the helpers
of `timeline_mouse.rs`, reading the project from the session:

- With a lane 0 → −60 dB over beats 0–32, a click on the line at bar 5 adds a point at beat 16 with −30 dB
  (±0.05); a click 10 px above the line adds nothing and only moves the cursor.
- On a track without a lane, a click on the base-value line adds the first point at the base value.
- A double-click on empty space at mid-height of a volume row adds a point at −27 dB (±1.5) at the snapped
  bar; with Alt it lands on the nearest beat; the project has no new clip.
- A click on a point sends no command and outlines it; right-click removes it; right-click on a clip in the
  mode removes nothing.
- Pressing on a point and moving two bars right and up: before release the project is unchanged and the
  envelope's drawn point is at the pointer; after release the point has moved in beat and value and one Ctrl+Z
  restores both.
- A drag past the next point stops one tick before it; a drag below the row stops at the minimum; a drag left
  of beat 0 stops at 0.
- With Shift held, 10 px of vertical movement changes the value by a tenth of what 10 px does without it.
- Esc during a drag, and a release at the origin, send no command.
- Hovering a point shows its value in the readout.
- With the prompt open no gesture edits; with the mode off the same clicks behave as in `timeline_mouse.rs`.
- On `filter1.cutoff`, a double-click at mid-height adds a point near 632 Hz (±5 %).

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --locked --test automation_mouse --test automation_keys --test timeline_mouse --test timeline_cursor
```
