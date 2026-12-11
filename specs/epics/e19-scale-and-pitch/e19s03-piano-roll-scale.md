# e19s03: Show the scale in the piano roll and snap notes with Ctrl+K

## Requirements
MODIFIED: **Before:** the piano roll shades black-key rows (`pitch_rows`, crates/ff-ui/src/piano_roll/paint.rs:277–289, `matches!(pitch % 12, 1 | 3 | 6 | 8 | 10)`) and draws every note the same way (`draw_note`, paint.rs:132); it has no idea of a key, and e06 explicitly left scale highlighting out (specs/epics/e06-ui-detail-pass/scope.yaml:78). **After:** when the song has a scale, the roll shades the rows outside the scale, marks off-scale notes, and Ctrl+K snaps notes through `scale fix`.

- Rows: with a song scale, `draw_grid_rows` (paint.rs:291) shades rows whose pitch class is outside `Scale::pitch_classes()` instead of the black-key rows, and draws the root rows' top line in the accent colour. The key gutter (`draw_keys`, paint.rs:306) keeps its piano look. Without a scale, nothing changes.
- Notes: an off-scale note on a note track (not a kit track, same rule as e19s02) keeps its fill and gets a two-pixel inner outline in `palette.yellow` (the limiter-readout colour, crates/ff-ui/src/transport_bar.rs:100; red stays reserved for recording and missing audio); a selected off-scale note keeps the selection edge and shows the yellow as an inner band, so both states stay visible. Velocity stems are unchanged.
- Key: Ctrl+K in the piano roll (`KeyAction::SnapToScale` in crates/ff-ui/src/piano_roll/input.rs beside Ctrl+U at :108; Ctrl+K is unbound in the roll and in the global map, crates/ff-ui/src/keys.rs) runs `scale fix <track> <selected note IDs>`, or `scale fix <track>` when no note is selected, through the same command path as quantize (input.rs:221). The reply's `fixed` notes stay selected. Errors (`no_scale`, `nothing_to_fix`, kit track) appear where other refused roll edits appear and change nothing.
- Help: the piano-roll help overlay (crates/ff-ui/src/keys/help.rs) lists `Ctrl+K  Snap notes to the song scale`.
- Scene: new `tools/shot/scale-roll.scene` with a D minor song, a note clip holding in-scale notes and two off-scale notes (one selected), opening the roll. Capture before Ctrl+K so the outline and selection are visible; the keyboard test covers the state after the edit. Check both pictures with `bash tools/shot.sh scale-roll`.

Reason for Depth: the roll calls `scale fix` rather than editing notes itself so the window and the CLI give identical results and one undo step.

Impact: `crates/ff-ui/src/piano_roll/paint.rs` (rows, `draw_note`), `crates/ff-ui/src/piano_roll/input.rs` (key and action), `crates/ff-ui/src/keys/help.rs`; new `tools/shot/scale-roll.scene`. Dependents: every piano-roll scene (roll.scene, velocity.scene, keys.scene) must look unchanged because they set no scale; crates/ff-ui/tests/piano_roll_view.rs and piano_roll_keys.rs. Test gap: no UI test reads row shading; add one that compares the painted row colours with and without a scale.

About 300 authored lines including tests and the scene.

Accepted limits: Ctrl+K always rounds ties down; use `scale fix --round up` from the prompt or CLI for the other direction. Kit tracks show no scale marking. Off-scale notes in other clips of the track are not drawn in the roll, but Ctrl+K with no selection fixes them too, as `scale fix TRACK` does.

## 17. Acceptance
- `crates/ff-ui/tests/piano_roll_view.rs`: with a D minor scale, the row for D#4 is shaded and the row for D4 is not; without a scale, black-key rows are shaded as before; an off-scale note is painted with the yellow outline and an in-scale note is not.
- `crates/ff-ui/tests/piano_roll_keys.rs`: Ctrl+K with two selected notes (one off-scale) sends `scale fix t1 <both IDs>` and leaves the fixed note selected; Ctrl+K with no selection sends `scale fix t1`; Ctrl+K without a song scale changes no note; one `undo` restores the pitches.
- Existing roll scenes unchanged; `bash tools/shot.sh scale-roll` pictures checked.
