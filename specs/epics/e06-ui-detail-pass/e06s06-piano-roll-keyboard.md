# e06s06: A keyboard strip and velocity shading in the piano roll

## 1. Story

As someone editing notes, I can read the octave and pitch row at a glance and tell the soft notes from the loud ones in either theme.

## 2. Type, risk, context

Feature, P2, 3 BCPs. Depends on e06s02 for `Palette::track_colour` and `Palette::mix`, and on e06s01 through it. Runs beside e06s03 and e06s05.

Accepted limits: the strip does not audition or select notes; playback highlights scheduled notes of the displayed clip, not MIDI input, sample tails or notes of other clips. No velocity lane or new shortcut.

## 3. Context and dependents

`Roll::show` in `crates/ff-ui/src/piano_roll.rs:130–191` reserves a pitch gutter, sets the grid geometry for pointer input, and calls `paint::draw`. `crates/ff-ui/src/piano_roll/paint.rs:76–151` darkens the accent for low velocities and writes C labels and the hovered pitch in the gutter. `view::playhead` maps repeats to the first pass in `crates/ff-ui/src/piano_roll/view.rs:30–37`. Keep the gutter width, grid origin, row height, clipping and hit tests. Pass the existing target's track colour to `paint::draw`; no new view state.

- `crates/ff-ui/tests/{piano_roll.rs,piano_roll_clip.rs,piano_roll_keys.rs,piano_roll_mouse.rs,piano_roll_view.rs}` cover geometry, clipping, selection and input. Keep the note strokes and box outline; mouse tests locate the transparent selection outline by its colour and geometry.
- `crates/ff-ui/tests/piano_roll_speed.rs` uses velocity 127 and guards painting cost. The new playback highlight scan must reuse the note paint pass, not scan notes per pitch.
- `pitch_name` in `crates/ff-ui/src/piano_roll/paint.rs` is also used in `crates/ff-ui/src/app.rs` for patch audition feedback. Keep its output unchanged.

Files: `crates/ff-ui/src/piano_roll.rs`, `crates/ff-ui/src/piano_roll/paint.rs`, `crates/ff-ui/tests/piano_roll_keyboard.rs` (new), `tools/shot/roll.scene` (new), `README.md`. No new packages.

## 5. Requirements

#### MODIFIED: Pitch gutter

**Before:** pitch row backgrounds run through the gutter; C rows and the hovered row have a text label.

**After:** paint a sharp keyboard in the same gutter. White keys use `lighter_background`, black keys use `dark_background` and stop one character cell short of the right edge. Use 1 px row dividers inside the gutter. Keep the C labels and hover pitch label legible in the theme. Align keys and grid rows with `View::y_of` even during vertical scrolling. A click in the strip does not edit a note.

#### MODIFIED: Note fill

**Before:** the accent is darkened by velocity. **After:** fill with `Palette::mix(track_colour, 0.40 + 0.60 * (velocity - 1) / 126)`. Keep selected and unselected borders, note geometry and drag previews unchanged.

#### ADDED: Hover and playback cues, both optional

Highlight the key for the row under the pointer, whether the pointer is on the key or over the grid, with an inside accent stroke. For playback, fill sounding keys with the track colour and use `Palette::on` for any labels on that fill. Build a fixed 128-pitch bitset while painting the notes. Only set bits when transport is playing and the real position lies in the displayed clip's span; test the first-pass position against `[note.start, note.end)`. Read committed notes, not drag previews. None light after stop. Use the existing transport redraw, with no extra timer.

## 17. Acceptance

A kittest case proves C labels and black/white key geometry line up after scroll, the gutter does not edit, and fills for velocities 1, 64 and 127 match the track's palette mix without changing hit boxes. Test hover leaving the strip and playback position inside, at the end of, and outside a note, including a repeat. Drive the paint test with fixed positions, not sleeps.

`roll.scene`: add one note track and a four-bar clip with C3, D#3 and C4 at three velocities; focus the timeline, then press Return on the clip. Check for `lighter_background` and at least 100 pixels of `blue` in each theme, then look at both pictures for the C labels, aligned keys and distinct velocity fills. Read the release speed test against its existing bound.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --locked --test piano_roll_keyboard --test piano_roll --test piano_roll_clip --test piano_roll_keys --test piano_roll_mouse --test piano_roll_view
cargo test -p ff-ui --locked --release --test piano_roll_speed
bash tools/shot.sh roll
```
