# e06s03 — Clips with a title strip and their notes inside

## 1. Story

As a person arranging a song, I see each clip's notes drawn small inside it under a padded title, so that I can
tell clips apart and find a part without opening the piano roll.

## 2. Type, risk, context

- Type: feature (display). Risk: P2. BCPs: 5.
- Depends on: e06s02 (track colours, `Palette::mix`, `Palette::on`), e04s06 (audio clips and their waveforms in
  the timeline). Runs beside e06s05 and e06s06.
- Shared reference: `specs/epics/e06-ui-detail-pass/scope.yaml` (constraints, decisions).

Accepted limits: a pass draws at most 512 notes (the first 512 by start); a pass narrower than 8 px draws no
notes; the small notes show pitch within the clip's own range, so two clips' heights cannot be compared; the body
colour is a mix, so the screenshot check counts only the title strips; a clip whose audio file is missing keeps
e04s06's look and gets no title strip.

## 3. Context

Today a clip is one rectangle per loop pass, filled edge to edge
(`crates/ff-ui/src/timeline/paint.rs:56–74`); after e06s02 the first pass has the track's colour and repeats have
`mix(track colour, 0.55)`. The label is drawn at the rectangle's left edge with no padding and is dropped whole
when it does not fit (`text_if_fits` in `crates/ff-ui/src/timeline/paint.rs`). A row is three text rows high
(`crates/ff-ui/src/timeline.rs:15`), and a clip's block is the row less 1 px above and below (`crates/ff-ui/src/timeline/paint.rs:50`).
The selected clip has a 1-px accent outline (`crates/ff-ui/src/timeline/paint.rs:80–85`), which disappears on a clip whose track colour is
the theme's accent. e04s06 draws an audio clip's waveform as vertical lines over the clip.

Purpose and contract of the clip look: the top text row of a clip is its title strip, the rest is its body, and
whatever is inside the clip (notes, or e04s06's waveform) is drawn in the body as lines. Contract: every filled
rectangle of a clip is a strip or a body, and the content is line shapes, so tests and later stories can tell
them apart by shape and colour.

Files touched: `crates/ff-ui/src/timeline/paint.rs`, `crates/ff-ui/src/timeline/clip_paint.rs` (new, the clip's
strip, body and notes), `crates/ff-ui/src/timeline.rs` (the module line),
`crates/ff-ui/tests/{timeline_clips.rs (new), timeline.rs, timeline_cursor.rs, timeline_mouse.rs,
timeline_speed.rs, timeline_audio.rs}`, `tools/shot/clips.scene` (new), `README.md`.

No new external packages.

### Dependents

- `first_passes` in `crates/ff-ui/tests/timeline.rs:226–241` and the finder in
  `crates/ff-ui/tests/timeline_speed.rs:48–55` find rectangles filled with the track's colour and no stroke.
  After this story those are the first passes' title strips; `timeline.rs:222–223` still finds exactly one per
  clip because notes are lines.
- `external_loop_edits_paint_four_contiguous_passes_with_dimmer_repeats`
  (`crates/ff-ui/tests/timeline.rs:276–307`) collects rectangles with the first pass's top, height and width and
  expects four, the repeats in another fill, and a text shape `c1 ×4`. It holds because every pass keeps a strip
  of the same size; it now measures strips.
- `crates/ff-ui/tests/timeline_mouse.rs:196` looks for the clip's fill under the pointer in the middle of the
  row, which is now the body: it asks for `mix(track colour, 0.28)`.
- `crates/ff-ui/tests/timeline_cursor.rs:70–100` counts accent outlines to see the chosen clip; it counts 2-px
  foreground outlines instead. `cursor()` (`timeline_cursor.rs:40–43`) and `bar_cursor`
  (`timeline_mouse.rs:28–32`) take the first foreground outline and keep working because the bar cursor is drawn
  before the chosen clip's outline.
- The drag preview stays a 2-px accent outline (`timeline_mouse.rs:176–200, 256–270, 334–344`).
- `crates/ff-ui/tests/timeline_audio.rs` (e04s06) finds audio body rectangles and waveform lines. Use the
  0.28/0.16 body fills and first/repeat waveform colours from this story; sample and line counts per pixel
  of width stay the same, and peak lookup, trims and missing-file hatching are unchanged.
- `crates/ff-ui/tests/timeline_speed.rs` keeps its bound of 4 ms for 32 tracks of 64 clips.

## 5. Requirements

#### MODIFIED: A clip is a title strip over a body

**Before:** each pass is one rectangle in the track's colour (repeats at 0.55), with the label at its left edge.

**After:**

- The top text row of the block is the title strip: the track's colour on the first pass,
  `mix(track colour, 0.55)` on repeats. Every pass has a strip of the same height.
- The rest is the body: `mix(track colour, 0.28)` on the first pass, `mix(track colour, 0.16)` on repeats.
- The 1-px `background` line between passes stays, over strip and body.
- Corners stay square and no shape has a stroke.

#### MODIFIED: The clip label

**Before:** drawn at the clip's left edge, or not at all when it does not fit.

**After:** drawn in the first pass's title strip, 4 px from its left edge and centred in its height, in
`on(track colour)`. When the label is wider than the strip less 8 px it is cut and ends in `…`; when fewer than
three characters and the `…` fit, nothing is drawn. An audio clip's label (the file stem, e04s06) follows the
same rule.

#### ADDED: Notes inside a clip

- Each note is one horizontal line in the body. Use its absolute song beat from `Note::start`, as
  `crates/ff-ui/src/piano_roll/view.rs:136–142` does. Offset by the current pass start minus `clip.start()`
  from `View::clip_passes`, not by the clipped rectangle's left edge. Cut the line at the visible pass edges.
- Height: the clip's lowest note sits at the bottom of the body and its highest at the top, 2 px inside the
  body's edges. When the clip's notes span fewer than 12 semitones the range is widened to 12, centred on them.
- The line's width is the body's height divided by the number of semitones in the range, at least 1 px and at
  most 3 px. A note shorter than 1 px on screen is drawn 1 px long.
- Colour: the track's colour on the first pass, `mix(track colour, 0.55)` on repeats.
- A pass narrower than 8 px draws no notes, and a pass draws at most its first 512 notes. Only clips on screen
  are visited, as today.

#### MODIFIED: Audio clips share the frame

**Before:** e04s06 fills an audio clip with a soft track colour and draws the waveform over the whole block.

**After:** an audio clip has the same strip and body; its waveform is drawn in the body, in the track's colour
on the first pass and `mix(track colour, 0.55)` on repeats. A clip whose file is missing is unchanged.

#### MODIFIED: The chosen clip's outline (extra, can be struck)

**Before:** 1 px, accent, outside the clip.

**After:** 2 px, `foreground`, outside the clip, drawn after the bar cursor.

#### ADDED: An outline under the pointer (extra, can be struck)

While the pointer is over a clip and no drag is under way, that clip has a 1-px `dark_foreground` outline inside
its edge. It needs no repaint of its own: pointer movement already repaints.

#### MODIFIED: Documents

**Before:** README.md's window section says clips show their ID.

**After:** it says a clip shows its title and its notes, and how repeats look.

## 17. Acceptance

The targeted tests below pass and the pull request's full `ci` check is green.

Checked by tests in `crates/ff-ui/tests/timeline_clips.rs` (new), using the kittest fixture:

- A clip of four bars with notes C3, C4 and C5 paints one strip in `t1`'s colour, one body in
  `mix(colour, 0.28)` below it, and three line shapes in the body in `t1`'s colour; the C5 line is above the C4
  line, which is above the C3 line, and all lie inside the body.
- A clip whose notes are all C4 paints its line in the middle of the body.
- After `clip loop c1 4` there are four strips, four bodies and twelve lines; the repeats use the three repeat
  colours.
- A note that runs past the clip's end is cut at the clip's right edge.
- Zoomed out until a pass is narrower than 8 px, the clip paints no note lines.
- The label text shape starts 4 px right of the strip's left edge; a clip one bar wide with the label `c10 ×12`
  shows a text ending in `…`; a clip two cells wide shows no text.
- With the bar cursor on a clip, there is one 2-px foreground outline around the clip, and the first foreground
  outline is still the bar cursor.
- With the pointer over a clip there is one 1-px `dark_foreground` outline, and none after the pointer leaves.

The existing tests in `crates/ff-ui/tests/{timeline.rs, timeline_cursor.rs, timeline_mouse.rs,
timeline_audio.rs}` pass with the changes listed under Dependents, and `timeline_speed.rs`, with 16 notes added
to each clip, keeps its 4 ms bound.

Checked by `bash tools/shot.sh clips` (`tools/shot/clips.scene`: two tracks; on `t1` a four-bar clip with eight
notes over two octaves, looped twice; on `t2` a clip without notes; timeline focus with the bar cursor on
`t1`'s clip): in both themes the picture has at least 300 pixels of `blue`, at least 300 of `green`, and
`foreground`. Both pictures are looked at: the notes read as a melody, the titles are padded and readable, the
repeat is dimmer than the first pass, and the chosen clip's outline is plain on both themes.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --locked --test timeline_clips --test timeline --test timeline_cursor --test timeline_mouse --test timeline_audio
cargo test -p ff-ui --locked --release --test timeline_speed
bash tools/shot.sh clips
```
