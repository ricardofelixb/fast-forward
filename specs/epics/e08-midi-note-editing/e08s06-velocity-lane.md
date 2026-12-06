# e08s06: A velocity lane under the roll

## 1. Story

As someone shaping dynamics, I can see every note's velocity as a stem under the piano roll, lined up with the note's start, and hide the lane with V when I want the rows back.

## 2. Type, risk, context

Feature, P2, 3 BCPs. No dependencies; touches only ff-ui and runs beside e08s01. e08s07 adds editing.

Accepted limits: the lane is display only in this story. Its height is fixed and cannot be dragged. It shows note-on velocity only; no chance, deviation or release velocity lanes. Notes that start at the same time draw their stems on top of each other.

## 3. Context and dependents

What Ableton Live does (Live 12 manual, [Editing MIDI](https://www.ableton.com/en/live-manual/12/editing-midi/), "The MIDI Note Editor Layout" item 7 and "Editing Velocities"): "Below the MIDI Note Editor you will find Velocity and Chance Editor lanes"; the Velocity Editor is shown by default, can be shown or hidden, and resized by dragging the divider. Each note has a velocity marker under its start. "Velocity values will be shown numerically in the Velocity Editor's lane header", and "Live highlights the velocity marker for whichever note your mouse is hovering over" to tell stacked markers apart. In the note editor, "note velocity is visually indicated by the amount of saturation in the note's color."

| Live | Fast Forward | |
| --- | --- | --- |
| Velocity lane under the notes, shown by default | same | match |
| Show/hide toggle | V shows or hides it | match |
| Resizable by its divider | fixed at four rows | simpler |
| A marker per note at its start | a stem per note at its start, height by velocity | match |
| Value in the lane header | value of the hovered stem in the lane's gutter | match |
| Hovered note's marker highlighted | hovered and selected stems highlighted | match |
| Note colour saturation follows velocity | already so since e06s06 | match |
| Chance and release-velocity lanes | none | deferred |

Code this builds on:

- `crates/ff-ui/src/piano_roll.rs`: `Roll::show` (:130–191) computes `grid` from the allocated rect (pitch gutter on the left, ruler on top), stores `editor.size = grid.size()`, calls `editor.pointer(&response, grid, ..)` and `paint::draw(ui, (rect, grid), editor, ..)`. `Editor::reveal` and the vertical scroll use `editor.size.y`.
- `crates/ff-ui/src/piano_roll/paint.rs`: one loop over the notes (:76–106) paints fills with `palette.mix(track_colour, 0.40 + 0.60 * (vel - 1) / 126)` and collects the sounding-key bitset; `view.x_of(beat)` and `view.note_rect` give geometry.
- `crates/ff-ui/src/piano_roll/input.rs`: `pressed` maps bare keys (:91–100); bare `V` is unbound in the roll and globally.

Contracts to keep: the grid's origin and row height, so existing hit tests hold; with the lane hidden the roll is pixel-for-pixel what it is today; pointer presses in the lane do not reach the note grid (no box select, no note add on double-click); the release bound in `crates/ff-ui/tests/piano_roll_speed.rs` (5 000 notes under 4 ms a frame) holds with the lane shown.

Files: `crates/ff-ui/src/piano_roll.rs`, `crates/ff-ui/src/piano_roll/paint.rs`, `crates/ff-ui/src/piano_roll/input.rs`, `crates/ff-ui/src/keys/help.rs`, `crates/ff-ui/tests/piano_roll_velocity.rs` (new), `crates/ff-ui/tests/piano_roll_speed.rs`, `tools/shot/velocity.scene` (new), `README.md`. No new packages.

### Dependents (from the impact map)

- `crates/ff-ui/tests/{piano_roll.rs,piano_roll_clip.rs,piano_roll_keys.rs,piano_roll_mouse.rs,piano_roll_view.rs,piano_roll_keyboard.rs}` place pointers by grid geometry measured from the top-left; the lane takes space from the bottom only. Tests that click near the bottom edge or count visible rows need their geometry re-read, not their assertions loosened.
- `tools/shot/roll.scene` (e06s06) expects `lighter_background` and 100 px of `blue`; it must still pass with the lane shown.
- `App::draw_roll` (`crates/ff-ui/src/app.rs:409`) and the drawer height (`Alt+Up/Down`) decide how tall the roll is; the lane must give way when the drawer is short.
- Untested today and mattering here: the roll at very small drawer heights.

## 5. Requirements

#### MODIFIED: Roll layout

**Before:** the note grid fills the roll below the ruler and right of the pitch gutter.

**After:** when the lane is shown, the bottom four rows' height (`4 * row_height`) below a 1 px divider in `dark_background` is the velocity lane, spanning the grid's width, with the pitch gutter's column beside it as the lane's gutter. The note grid ends at the divider, and `editor.size`, scrolling and `reveal` use the shorter grid. If the note grid would be left with fewer than four rows, the lane is not drawn and the grid keeps the full height. The lane is shown by default; the flag lives on `Roll` and applies to every track.

#### ADDED: Stems

For each note of the open clip whose start is in view, draw a stem 3 px wide with its left edge at `x_of(note.start)`, rising from the lane's bottom to `max(2 px, lane_height * vel / 127)`, filled with the note's own fill colour. Selected notes' stems are drawn after the others and outlined in `palette.foreground`, as selected notes are. The stem under the pointer (nearest start within 4 px; a selected note wins a tie) is outlined in `palette.accent`. The lane's gutter shows `vel` and, while a stem is hovered, its value (`vel 96`). The lane scrolls and zooms in time with the grid and does not move when pitches scroll. Draw stems in the existing note loop; do not scan the notes a second time per frame for hover.

#### ADDED: V shows and hides the lane

Bare V in the roll toggles the flag. No command is sent and no undo step is made. Add the row `V  Show / hide velocity lane` to `ROLL_KEYS` and the README.

## 17. Acceptance

`crates/ff-ui/tests/piano_roll_velocity.rs`:

- notes with velocities 1, 64 and 127 have stems whose heights are 2 px, about half and the full lane, with left edges at their starts' x; the stems move with horizontal pan and zoom and stay put on vertical scroll;
- a selected note's stem has the foreground outline; hovering a stem shows its value in the gutter and the accent outline;
- V hides the lane and the grid regains the height; V again restores it; neither adds an undo step;
- a drawer too short for four grid rows plus the lane shows no lane;
- a click, double-click and drag that start in the lane add, select and box-select nothing in the grid.

The existing roll tests pass with geometry re-read where the grid got shorter. `piano_roll_speed` passes in release with the lane shown.

`tools/shot/velocity.scene`: one note track, a four-bar clip, six notes with velocities rising from 20 to 127 and two at the same start; open the roll. Expect `lighter_background` and at least 100 px of `blue`. Look at both pictures: stems line up with note starts, heights rise left to right, the divider and `vel` label read in the light and the dark theme. Run `roll` too and look for the lane under the keyboard strip.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --locked --test piano_roll_velocity --test piano_roll --test piano_roll_clip --test piano_roll_keys --test piano_roll_mouse --test piano_roll_view --test piano_roll_keyboard
cargo test -p ff-ui --locked --release --test piano_roll_speed
bash tools/shot.sh roll velocity
```
