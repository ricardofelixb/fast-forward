# e01s11 — Piano roll

## 1. Story

As a person at the desk, I see the selected track's notes on a pitch-and-time grid in the middle of the window
and add, move, stretch and delete them with the keyboard or the mouse, each gesture one undo step, while the
agent's edits and my recordings show up on the same grid as they land.

## 2. Type, risk, context

- Type: feature. Risk: P0. BCPs: 8.
- Depends on: e01s10.
- Shared reference: `specs/epics/e01-fast-forward-v1/architecture.md` §2 and §3 (GUI toolkit).

Accepted limits: one track's notes at a time; no velocity lane (velocity shows as brightness and changes with
keys or `note set`); no copy and paste; no sound when a note is clicked or added; no quantize; a drag shows its
result while dragging and reaches the project only on release; the view does not follow the playhead off
screen.

## 3. Context

After e01s10 the centre of the window is empty. This story fills it with the piano roll, a widget painted with
`egui::Painter` and driven by pointer and key input. It adds no command: everything it does is `note add`,
`note set`, `note remove`, `loop set` or `seek` from the registry (e01s03, e01s08), sent through
`SessionHandle::execute`, with `batch` when a gesture touches several notes.

Files touched: new `crates/ff-ui/src/piano_roll.rs` with its children `crates/ff-ui/src/piano_roll/{view.rs,
paint.rs, input.rs}` (the gate's `mod_module_files` lint rejects `mod.rs`), `crates/ff-ui/src/{app.rs, keys.rs}`,
`README.md`.

No new external packages.

Verified details: the `egui::Painter`, `Sense` and `Response` calls were not read line by line during planning.
Read their 0.38.0 docs before writing `paint.rs` and `input.rs`.

## 5. Requirements

#### ADDED: View mapping (`piano_roll/view.rs`)

- `View { beats_per_px, first_beat, row_height, top_pitch, grid }` with pure functions:
  `beat_at(x) -> f64`, `x_of(beat) -> f32`, `pitch_at(y) -> u8`, `y_of(pitch) -> f32`, `snap(beat) -> f64`,
  `note_rect(&Note) -> Rect`, `hit(pos, &[Note]) -> Option<Hit>` where `Hit` says which note and whether the
  pointer is on its body or within 6 px of its right edge.
- The grid step is one of 1, 1/2, 1/4, 1/8, 1/16 beat, and 1/3, 1/6 for triplets; it starts at 1/4. Snap rounds
  to the nearest step; holding Alt turns snap off.
- Pitch stays within 0 to 127 and time at or above 0 under every scroll and zoom.
- When a track is selected for the first time, the view centres on the middle of its notes' pitch range, or on
  C4 when it has none.
- Reason for depth: all geometry lives in `view.rs` as pure functions so the hard parts are tested without a
  window.

#### ADDED: Painting (`piano_roll/paint.rs`)

- Left column: one row per pitch with the note name on every C and on the row under the cursor; rows of black
  keys are a shade darker (dark_background against background).
- Grid: a line per grid step in the muted colour, stronger on beats and strongest on bars (every 4 beats), with
  bar numbers in a ruler on top. Lines closer than 4 px are skipped, coarser lines first to stay.
- Notes: sharp rectangles in the accent colour, brightness scaled by velocity (40 % at velocity 1 to 100 % at
  127), a 1 px outline in the background colour; selected notes are outlined in the foreground colour.
- The loop range is a band in the ruler; the playhead is a 1 px accent line that moves while the transport runs;
  the cell cursor is an outlined cell.
- Notes being recorded are not drawn until the take or the loop pass ends (e01s09).
- Only notes and lines inside the visible rectangle are painted.
- Every colour comes from the palette (e01s10).

#### ADDED: Keyboard editing (`piano_roll/input.rs`)

Tab moves focus between the track list and the piano roll; the focused panel has the accent outline. With the
piano roll focused:

| Key | Does |
| --- | --- |
| Arrows | move the cell cursor by one grid step or one semitone; the view scrolls to keep it visible |
| Page Up, Page Down | move the cursor one octave |
| Enter | `note add` at the cursor with the current length and velocity 100, and select it; on a note, select it |
| Shift+Arrows | move the selected notes by one grid step or one semitone (`note set`) |
| Alt+Left, Alt+Right | shorten or lengthen the selected notes by one grid step (`note set --length`) |
| , and . | lower or raise the selected notes' velocity by 10 (`note set --vel`) |
| Delete, Backspace | `note remove` on the selected notes |
| Ctrl+A, Esc | select all notes of the track, clear the selection |
| [ and ] | finer or coarser grid step |
| Ctrl+= and Ctrl+-, or Ctrl+scroll | zoom time in and out around the cursor |
| P | `seek` to the cursor |
| Shift+L | `loop set` from the first selected note's start to the last selected note's end |

- The current length starts at one grid step and takes the length of the last note added or resized.
- A move that would push any selected note below beat 0 or outside pitch 0 to 127 moves none of them.
- The keys of e01s10 that are not in this table (Space, R, L, C, Ctrl+Z, `:` …) work in both panels.

#### ADDED: Mouse editing (`piano_roll/input.rs`)

- Double-click on an empty cell: `note add` there, snapped. Click on a note: select it (Shift adds to the
  selection). Click on an empty cell: move the cursor and clear the selection.
- Drag a note's body: move the selected notes in time and pitch. Drag a note's right edge: change the length of
  the selected notes. Drag on empty space: box selection.
- Right-click on a note: `note remove`.
- Scroll moves pitch, Shift+scroll moves time, Ctrl+scroll zooms time around the pointer.
- Click in the ruler: `seek`. Drag in the ruler: `loop set` over the dragged range, and `loop on`.

#### ADDED: One gesture, one undo step

- Every key press in the table and every finished mouse gesture sends exactly one request: one command for one
  note, a `batch` for several.
- While a drag is in progress nothing is sent; the notes are drawn at their dragged position. Release sends the
  request; Esc during the drag cancels it and sends nothing. A drag that ends where it began sends nothing.
- A refused command (for example a length below the model's shortest) shows its error in the status line and
  changes nothing.
- Selection holds note ids. Ids that no longer exist after any change, from the window, the shell or an undo,
  leave the selection.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by unit tests on `view.rs`:

- `beat_at(x_of(b))` returns `b` and `pitch_at(y_of(p))` returns `p` for a range of zooms and scrolls.
- With grid 1/4, `snap(1.1)` is 1.0 and `snap(1.13)` is 1.25; with snap off the value is unchanged.
- `hit` on a note 40 px wide reports the body at 10 px from its left edge and the edge at 37 px.
- Zooming around a pointer keeps the beat under the pointer fixed.
- Scrolling far past either end leaves pitch within 0 to 127 and the first beat at or above 0.

Checked with `egui_kittest` and a real session:

- With the roll focused and the cursor on C4 at beat 0, Enter adds a note C4, start 0, length 0.25, velocity 100;
  the snapshot has it and the undo depth grew by one.
- Shift+Up on that note makes it C#4 with the same id; Alt+Right makes its length 0.5; `.` makes its velocity
  110; Delete removes it. Each is one undo step, and four `undo` calls restore the note as first added.
- With three notes selected, Shift+Right moves all three and one `undo` moves all three back.
- Shift+Left with a selected note at beat 0 changes nothing and sends no command.
- A simulated drag of a note body by two grid steps and one row sends nothing until release, then one `note set`;
  the same drag ended with Esc sends nothing.
- A simulated drag of the right edge changes only the length.
- A box drag over two of three notes selects those two.
- Double-click on an empty cell adds one note there; right-click on it removes it.
- A drag in the ruler from beat 4 to beat 8 sets the loop to 4–8 and turns it on.
- `note add` through a second `SessionHandle` clone is painted on the next frame; removing a selected note that
  way drops it from the selection.
- With 5 000 notes on the track, one frame of the roll takes under 4 ms in a release build.

Checked by hand on this machine:

- `omarchy agent look app --out /tmp/ff-roll.png -- target/debug/ff open --no-audio --no-midi song.ffp` with a
  project of a few bars, in a dark and a light theme: notes, grid, ruler, playhead and cursor are all readable
  and nothing is rounded.
- Record a phrase from the keyboard: it appears when the take ends. Fix a wrong note with the keyboard only.
- While it plays, the playhead moves smoothly and `ff note add` from a shell shows at once.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo test -p ff-ui --release --locked --test piano_roll_speed
# The piano roll changes the project only through the session handle.
! grep -rn 'Document::' crates/ff-ui/src
```
