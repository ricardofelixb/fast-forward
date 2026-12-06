# e08s07: Drag velocities in the lane

## 1. Story

As someone shaping dynamics, I can drag a stem in the velocity lane up or down to make that note, or all the selected notes, louder or softer, see the value as I drag, and undo the whole gesture with one Ctrl+Z.

## 2. Type, risk, context

Feature, P2, 5 BCPs. Depends on e08s06. Runs after e08s05 in the roll's input code when both are in flight; it needs nothing from the command stories and can run beside e08s02.

Accepted limits: one gesture only, a relative drag. No drawing across stems, no ramp or line tool, no randomize, no typed value in the lane (use `note set --vel`). Notes pinned at 1 or 127 during a drag return to their spread if the pointer comes back before release, so making a group equal takes two drags. Alt+drag on a note body does not change velocity.

## 3. Context and dependents

What Ableton Live does (Live 12 manual, [Editing MIDI, "Editing Velocities"](https://www.ableton.com/en/live-manual/12/editing-midi/) and "Drawing Velocities"): "To change velocity for a MIDI note, click and drag on the associated marker in the Velocity Editor." "You can select multiple velocity markers to change by clicking with the Shift modifier held down", and dragging one moves them together. "To set a group of notes so that they all have the same velocity, select their markers ..., drag them up or down to either maximum or minimum velocity, and then adjust velocity to the desired value." Ctrl+Up/Down changes selected markers by 10, with Shift for fine steps; a value can be typed; Alt-dragging a selected note changes velocity without the lane. Draw Mode draws velocities across a grid division, or along a line for a crescendo; Randomize, Ramp and Velocity Deviation controls sit below the lane. Louder notes hit the instrument harder: velocity is "a note's loudness".

| Live | Fast Forward | |
| --- | --- | --- |
| Drag a marker to change its note | drag a stem | match |
| Shift+click adds markers to the selection | Shift+press on a stem adds its note to the roll selection | match |
| Dragging one selected marker moves all selected | same, by the same amount, each kept within 1–127 | match |
| Pin at max or min, then adjust, to equalise in one drag | two drags (pin and release, then drag back) | simpler |
| Ctrl+Up/Down by 10, Shift for fine | `,` and `.` by 10 (already there); the drag is the fine control | simpler |
| Typed value on a marker | `note set n1 --vel 96` in the prompt | simpler |
| Draw Mode, line, Ramp, Randomize, Deviation, Chance | none | deferred |
| Alt+drag on a note | none | deferred |

Code this builds on:

- `crates/ff-ui/src/piano_roll/input.rs`: `Change::Velocity(i16)` and `Editor::change` (:205–268) already build one `NoteSet { vel }` per selected note whose clamped value differs, and `request` (:533–545) wraps several in one `Request::Batch`, which is one undo step and all-or-nothing. `Drag { from, to, snap, kind }` with `DragKind::{Move, Resize, Box, Loop}`; `Drag::preview` returns `Preview::Notes(change)`; `Editor::pointer` (:331–430) starts drags and `finish` (:440–478) commits them.
- `crates/ff-ui/src/piano_roll/paint.rs` paints selected notes from the preview; `Change::rect` returns `None` for `Velocity`, so the note keeps its place and only its shade and stem need the previewed value.
- `Roll::cancel_drag` (`crates/ff-ui/src/piano_roll.rs:104`) is what Esc calls (`crates/ff-ui/src/app.rs:779`).
- e08s06's stem hit rule (nearest start within 4 px, a selected note wins a tie).

Contracts to keep: `,` and `.` behaviour and its test (`crates/ff-ui/tests/piano_roll_keys.rs:13`); a key pressed during a drag does nothing; note bodies, edges, box and ruler drags are unchanged; velocity stays 1–127 (`VELOCITY` in `crates/ff-core/src/registry.rs`).

Files: `crates/ff-ui/src/piano_roll.rs`, `crates/ff-ui/src/piano_roll/input.rs`, `crates/ff-ui/src/piano_roll/paint.rs`, `crates/ff-ui/tests/piano_roll_velocity.rs`, `tools/shot/velocity.scene`, `README.md`. No new packages.

### Dependents (from the impact map)

- `App::apply_roll` (`crates/ff-ui/src/app.rs:1099–1111`) executes the batch; nothing changes there.
- CLI parity is the existing `note set <note> --vel N`, one per note in `ff batch` for a group; the lane sends exactly that. `crates/ff-cli/tests/live_session.rs:181` (`apply_note_batch`) already covers a note batch over IPC.
- Other clients editing during a drag: `Editor::sync` prunes removed notes from the selection on a new snapshot; a drag in progress must commit only notes that still exist.
- Untested today and mattering here: a group velocity change where some notes are already at a limit. Cover it.

## 5. Requirements

#### ADDED: Press on a stem

A primary press in the lane picks the stem under the pointer by e08s06's rule. If its note is not selected, it becomes the only selected note, or is added to the selection when Shift is held. If it is already selected the selection is kept. A press on empty lane does nothing and leaves the selection alone. Pressing focuses the roll as a press on the grid does.

#### ADDED: Drag changes the selected notes

Dragging from a stem changes every selected note by the same amount: one velocity step per pixel of upward movement from the press point, negative when dragging down, each note clamped to 1–127 from its value at the press. The pointer may leave the lane. While dragging, stems and note shades show the previewed values and the lane gutter shows the pressed note's previewed value. Nothing is sent until release.

On release the roll sends one `NoteSet` per note whose value changed, as a single command for one note or one batch for several: one undo step. If no value changed (the pointer returned, or every note was pinned at the limit it already had) nothing is sent. Esc cancels the drag and restores the picture. A click without movement only selects.

#### ADDED: Documentation and scene

README roll section: two sentences on the lane drag and that `,` and `.` still step by 10. `velocity.scene` gains nothing interactive (scenes have no pointer verb); its picture is unchanged by this story and is looked at again only to confirm that.

## 17. Acceptance

`crates/ff-ui/tests/piano_roll_velocity.rs`, with the pointer helpers of `crates/ff-ui/tests/piano_roll_mouse.rs`:

- press an unselected stem and drag up 20 px: only that note is selected and its velocity is 20 higher; one undo step; Ctrl+Z restores it;
- three selected notes at 30, 64 and 120, drag one up 20 px: 50, 84 and 127 in one undo step, as one batch; drag down 200 px: all 1;
- during the drag, before release, the project is unchanged while the stems and the gutter value show the preview;
- Esc during the drag sends nothing; returning to the press point sends nothing and adds no undo step;
- Shift+press on a second stem adds it to the selection; a press on empty lane changes nothing;
- of two notes at the same start, the selected one is picked;
- a note removed by another client during the drag is left out of the commit and the rest still apply;
- a key pressed during the drag (`.`, Ctrl+U) does nothing;
- a drag that starts on a note body, a note edge, empty grid or the ruler behaves as before.

`piano_roll_speed` passes in release. `bash tools/shot.sh velocity` still passes and the pictures match e08s06's.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --locked --test piano_roll_velocity --test piano_roll_mouse --test piano_roll_keys
cargo test -p ff-ui --locked --release --test piano_roll_speed
bash tools/shot.sh velocity
```
