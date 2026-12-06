# e06s04 — A ruler and bar lines that fit the zoom

## 1. Story

As a person arranging a song, I see bar numbers that never crowd, bar lines behind the clips, and plain space
below the last track, so that I can read where I am at any zoom.

## 2. Type, risk, context

- Type: feature (display). Risk: P2. BCPs: 5.
- Depends on: e06s01 (screenshot check), e04s06 (it changes `Timeline::draw` and the ruler's neighbours). Runs
  beside e06s02 and e06s07.
- Shared reference: `specs/epics/e06-ui-detail-pass/scope.yaml` (constraints, decisions).

Accepted limits: a bar is four beats, as everywhere in the window today; rows below the last track show no bar
lines, so the playhead is the only vertical mark there; the playhead's colour follows the session's state at the
last repaint.

## 3. Context

Today the ruler labels every bar, every 2nd, every 4th or every 8th, chosen from the number's width alone
(`crates/ff-ui/src/timeline/paint.rs:272–301`), with a 4-px tick per bar and no gap after the tick. Rows have no
bar lines. Every second row is filled with `dark_background` even if empty
(`crates/ff-ui/src/timeline/paint.rs:41–49`). The playhead is a 1-px accent line in every state
(`crates/ff-ui/src/timeline/paint.rs:108–111`), and the loop band has a `selection` fill and accent underline.

Purpose and contract of the strides: two functions on the timeline's `View` choose how many bars lie between
labels and between lines, from the width of a bar on screen. Contract: both return a power of four (1, 4, 16,
64, …), labels are never closer than the widest label on screen plus two characters, and lines are never closer
than 6 px.

Files touched: `crates/ff-ui/src/timeline/{view.rs, paint.rs}`,
`crates/ff-ui/tests/{timeline_view.rs, timeline_grid.rs (new)}`,
`tools/shot/grid.scene` (new), `README.md`.

No new external packages.

### Dependents

- `Timeline::draw` already receives recording state in `PaintState.status` from `crates/ff-ui/src/app.rs`;
  the caller and hit testing do not change.
- e06s02 and e06s03 edit the clip part of `Timeline::draw` (`paint.rs:45–65`); this story edits the lane fill
  before it, the ruler and the playhead after it.
- No existing test looks at lane fills, ruler shapes, `muted` lines or the playhead, so none changes; the
  finders for outlines (`crates/ff-ui/tests/timeline_cursor.rs:26–43`,
  `crates/ff-ui/tests/timeline_mouse.rs:19–32`) look only at rectangles with a transparent fill, so the
  playhead's cap must be a filled rectangle.
- `crates/ff-ui/tests/timeline_view.rs` tests `View` without a window; the stride functions are tested there.
- `crates/ff-ui/tests/timeline_speed.rs` keeps its 4 ms bound.

## 5. Requirements

#### ADDED: Strides on `View`

- `pub fn label_stride(&self, label_width: f32) -> u32`: the smallest of 1, 4, 16, 64, … for which that many
  bars are at least `label_width` wide on screen.
- `pub fn line_stride(&self) -> u32`: the smallest of 1, 4, 16, 64, … for which that many bars are at least
  6 px wide on screen.
- A bar is labelled, or gets a line, when `(bar - 1) % stride == 0`, so the first bar always is.

#### MODIFIED: Ruler labels and ticks

**Before:** stride 1, 2, 4 or 8 from the number's width; a 4-px tick per bar; the number at the tick.

**After:**

- The label stride is `label_stride(width of the widest bar number on screen + two characters)`: every bar,
  then bars 1, 5, 9, …, then 1, 17, 33, ….
- A labelled bar has a tick the full height of the ruler and its number 4 px right of the tick. Other bars at
  the line stride have a 4-px tick. Ticks are `dark_foreground`; numbers stay `foreground`.
- When beats are at least 12 px apart, each beat inside a bar has a 2-px tick in `muted` (extra, can be struck).

#### ADDED: Bar lines in the rows

- Behind the clips of every row that holds a track, a 1-px vertical line stands at each bar of the line stride:
  `muted` at 35% opacity on ordinary bars and full opacity at each retained phrase start (bars 1, 5, 9, …).
  Blend the faint lines onto the rows they cross. A sparse stride can skip phrase starts but cannot move them.
- The lines are drawn once per visible bar over the block of track rows, not once per row.

#### MODIFIED: Rows below the last track

**Before:** every second row down to the bottom of the pane is filled with `dark_background`.

**After:** only rows that hold a track alternate; the space below the last track is `background` with no fill
and no bar lines. The playhead and the focus outline still cover the whole pane.

#### MODIFIED: The playhead (extra, can be struck)

**Before:** a 1-px accent line over the pane.

**After:** the line, and a filled cap 7 px wide and 5 px high at its top in the ruler, are `accent` when
stopped, `green` when playing and `red` when `PaintState.status.recording` is true.

#### MODIFIED: The loop band (extra, can be struck)

**Before:** a `selection` fill with an accent line under it.

**After:** the same, with a 1-px accent line the height of the ruler at the loop's start and at its end.

#### MODIFIED: Documents

**Before:** README.md's window section does not describe the ruler.

**After:** it says how labels and lines thin out when zoomed out and what the playhead's colours mean.

## 17. Acceptance

The targeted tests below pass and the pull request's full `ci` check is green.

Checked by tests in `crates/ff-ui/tests/timeline_view.rs`:

- `label_stride` gives 1 when a bar is wider than the label, 4 when four bars are, 16 when sixteen are, and
  never a value whose span is narrower than the label; `line_stride` gives 1 at 6 px per bar and 4 at 5 px.

Checked by tests in `crates/ff-ui/tests/timeline_grid.rs` (new), using the kittest fixture:

- At the default zoom the ruler's number texts are 4 px right of full-height ticks and no two number texts
  overlap; at two zoom-outs with a fixture that shows roughly 80 bars, the numbers are 1, 5, 9, …. Use
  synthetic widths in `timeline_view` for stride 16 instead of changing the shipped zoom limits.
- With two tracks, faint and full-opacity `muted` lines span the two track rows and end at the
  bottom of the second; slots 1, 5, 9, … are `muted`; no grid line lies below the second row.
- No rectangle filled with `dark_background` lies below the last track's row; the first track's row has one.
- The playhead line and its cap are `accent` when stopped, `green` after `play`, `red` after `record`; the cap
  is 7 by 5 px with the line through its middle.
- With `loop set 8 16` and `loop on`, two accent lines the height of the ruler stand at bars 3 and 5.
- Zoomed in until beats are 12 px apart, three `muted` ticks stand between two bars' ticks.

Checked by `bash tools/shot.sh grid` (`tools/shot/grid.scene`: three tracks with a clip each, `loop set 8 16`,
`loop on`, timeline focus, zoomed out twice with `key ctrl+minus`): in both themes the picture has at least 300
pixels of `dark_background` and has `accent`. Look at both pictures: the ruler reads 1, 5, 9 with space
between the numbers, strong lines stand every four bars, rows below the third track are plain, and the
playhead's cap sits in the ruler. Shape tests check the thin line colours.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --locked --test timeline_view --test timeline_grid --test timeline --test timeline_cursor --test timeline_mouse
cargo test -p ff-ui --locked --release --test timeline_speed
bash tools/shot.sh grid
```
