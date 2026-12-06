# e06s02 — A colour for every track

## 1. Story

As a musician, I see each track's clips in that track's own colour and the same colour as a thin stripe on its
header, so that I can tell at a glance which clips belong to which track.

## 2. Type, risk, context

- Type: feature (display). Risk: P2. BCPs: 3.
- Depends on: e06s01 (screenshot check), e04s06 (audio clips in the timeline, which says "the track colour"),
  e05s07 (last story to change `track_list.rs` and `mixer_view.rs`).
- Shared reference: `specs/epics/e06-ui-detail-pass/scope.yaml` (decisions on track colours and on shading).

Accepted limits: a track's colour cannot be chosen and is not saved; with more than six tracks colours repeat;
a theme whose accent equals one of the six colours shows that track in the accent colour.

## 3. Context

Note clips use the accent, repeats use `palette.accent.gamma_multiply(0.55)`, and labels use `on_accent()` in
`crates/ff-ui/src/timeline/paint.rs:39–74`. `draw_audio` at `crates/ff-ui/src/timeline/paint.rs:115–175`
uses `palette.accent.gamma_multiply(0.2)` with an accent waveform. A `Button::selectable` track row has no
track colour and dims when inaudible (`crates/ff-ui/src/track_list.rs:20–52`). Omarchy defines `orange`, `cyan`
and `magenta`, which `Palette` does not yet read.

Purpose and contract of the track colour: one function gives the colour for a track ID, and everything that
draws a track (clips, header, mixer strip, later the piano roll's notes) asks it. Contract: the same ID gives the
same colour for as long as the theme does not change; the colour never comes from the project file.

Files touched: `crates/ff-ui/src/{theme.rs, timeline/paint.rs, track_list.rs, mixer_view.rs}`,
`crates/ff-ui/tests/{theme.rs, fixtures/colors.toml, track_colour.rs (new), fixtures/roll.rs, timeline.rs,
timeline_mouse.rs, timeline_speed.rs, timeline_audio.rs}`, `tools/shot/colours.scene` (new), `tools/shot/base.scene`, `README.md`.

No new external packages.

### Dependents

- Tests that find clip blocks by `fill == Palette::default().accent()`: `first_passes` in
  `crates/ff-ui/tests/timeline.rs:226–239`, the drag test at `crates/ff-ui/tests/timeline_mouse.rs:187–197`, the
  block count in `crates/ff-ui/tests/timeline_speed.rs:49–51`, and e04s06's `crates/ff-ui/tests/timeline_audio.rs`.
  They ask the palette for the track's colour instead; a helper in `crates/ff-ui/tests/fixtures/roll.rs` keeps it
  one call.
- `waveform_lines` and `audio_rects` in `crates/ff-ui/tests/timeline_audio.rs:63–86` find accent strokes
  and a gamma-scaled accent fill. Change those finders to the track's waveform colour and 0.2 body mix.
- The note label switches to `Palette::on`. Keep the existing black/white behaviour of `on_accent()` and its
  public tests in `crates/ff-ui/tests/theme.rs`; new surfaces use theme colours only.
- Outlines that stay in the accent colour and are found by it in tests: the focused pane
  (`crates/ff-ui/tests/timeline.rs:18–33`, `timeline_cursor.rs:45–49`, `piano_roll.rs:31`), the drag preview
  (`timeline_mouse.rs:187–194, 262–268, 340`) and the selected clip (`timeline_cursor.rs:80`). This story does not
  change them.
- `crates/ff-ui/tests/watch.rs` covers partial theme reloads. Keep the per-key fallbacks and invalid reload
  behaviour; the mixer mouse targets and accessible strip labels in `crates/ff-ui/tests/mixer_mouse.rs`
  must not move for the decorative line.

## 5. Requirements

#### ADDED: Track colours in `Palette`

- `Palette` reads `orange`, `cyan` and `magenta`, with fallbacks `#ff9f43`, `#5fd7d7` and `#d787d7`.
- `pub fn track_colour(&self, track_id: &str) -> Color32`: takes the number at the end of the ID (`t7` → 7) and
  returns entry `(n - 1) % 6` of blue, green, yellow, magenta, cyan, orange. An ID without a positive number
  that fits the ID's numeric range gives the accent. The cycle does not use the red key.
- `pub fn on(&self, fill: Color32) -> Color32`: the theme's `foreground` or `background`, whichever has the
  higher contrast ratio with `fill` (tie goes to `foreground`). Reuse the luminance calculation in `on_accent`.
- `pub fn mix(&self, colour: Color32, share: f32) -> Color32`: an opaque colour, `share` of `colour` and the rest
  `background`, per channel. Use it for opaque fills; the faint grid lines in e06s04 blend onto alternating
  lanes instead.

#### MODIFIED: Clip colour in the timeline

**Before:** every clip's first pass is filled with the accent and its repeats with the accent at 0.55; the label
is drawn in `on_accent()`; e04s06's audio clips use the accent at low alpha.

**After:** a clip's first pass is filled with `track_colour(track.id())`, its repeats with
`mix(track colour, 0.55)`, and the label is drawn in `on(track colour)`. Audio clips take the same track colour
wherever e04s06 used the accent for them (body `mix(track colour, 0.2)`, waveform full track colour); a
missing file keeps the error colour. The selected
clip's outline, the bar cursor, the drag preview and the playhead are unchanged.

#### MODIFIED: Track header

**Before:** a row has no colour of its own.

**After:** each row has a stripe 3 px wide at its left edge in the track's colour, from 1 px below the row's top
to 1 px above its bottom, drawn over the row's fill; the row's text starts after it. For a track that is not
audible (e05s07's dimming) the stripe is `mix(track colour, 0.4)`. The row's label, click and selection behave
as before.

#### MODIFIED: Mixer strip (extra, can be struck)

**Before:** a track's strip in the mixer has no colour of its own.

**After:** each track strip has a line 2 px high across its top in the track's colour. Return strips and the
master have none.

#### MODIFIED: The `base` scene

**Before:** `tools/shot/base.scene` (e06s01) expects at least 500 pixels of `accent`, the colour of its one clip.

**After:** it expects at least 500 pixels of `blue`, the colour of `t1`'s clip, and still expects
`dark_background`.

#### MODIFIED: Documents

**Before:** README.md's window section describes clips without colour.

**After:** it says each track has a colour from the theme, shown on its clips, its header and its mixer strip.

## 17. Acceptance

The targeted tests below pass and the pull request's full `ci` check is green.

Checked by tests in `crates/ff-ui/tests/theme.rs`:

- `track_colour` gives blue, green, yellow, magenta, cyan, orange for `t1`–`t6`, blue again for `t7`, the same
  for `t13`, and the accent for an ID without a number; none equals red in the default palette or the fixture.
- `orange`, `cyan` and `magenta` parse from `crates/ff-ui/tests/fixtures/colors.toml` and fall back per key.
- `on` chooses the higher-contrast theme colour on light and dark fills in both themes; `mix(c, 1.0)` is
  `c`, `mix(c, 0.0)` is the background, and the result is always opaque.

Checked by tests in `crates/ff-ui/tests/track_colour.rs` (new), using the kittest fixture:

- With three tracks holding one clip each, the three first-pass blocks are filled with the three track colours,
  and each header row holds a 3-px-wide rectangle of its colour at the row's left edge.
- After `track remove t2`, `t3`'s clip and stripe keep `t3`'s colour.
- A looped clip's repeats are filled with `mix(track colour, 0.55)`.
- After the palette is replaced (the theme changed), the next frame's blocks use the new palette's colours.
- With the mixer open, each track strip holds a 2-px-high rectangle of its track's colour and return strips
  hold none.

The existing tests in `crates/ff-ui/tests/{timeline.rs, timeline_mouse.rs, timeline_audio.rs}` pass with their
block finders asking for the track's colour, and `timeline_speed.rs` keeps its 4 ms bound.

`bash tools/shot.sh base` passes with its changed expectation.

Checked by `bash tools/shot.sh colours` (`tools/shot/colours.scene`: three tracks, a clip on each, the mixer
closed): in both themes the picture has at least 500 pixels each of `blue`, `green` and `yellow`, and lacks
`magenta`, `cyan` and `orange`. Both pictures are looked at: the stripes line up with their rows and the labels
are readable on all three colours.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --locked --test theme --test track_colour --test timeline --test timeline_mouse --test timeline_audio --test watch --test mixer_mouse
cargo test -p ff-ui --locked --release --test timeline_speed
bash tools/shot.sh base colours
```
