# e06s05 — Track headers in aligned columns

## 1. Story

As a person arranging a song, I read each track's name, instrument, volume, pan, mute and solo in the same place
on every row, so that I can compare tracks at a glance.

## 2. Type, risk, context

- Type: feature (display, two clicks). Risk: P2. BCPs: 5.
- Depends on: e06s02 (the header stripe and `Palette::mix`), e05s07 (pan, solo and dimming in the track list).
  Runs beside e06s03 and e06s06.
- Shared reference: `specs/epics/e06-ui-detail-pass/scope.yaml` (constraints, decisions).

Accepted limits: a name or instrument too long for its column is cut with `…`; the track list keeps its width
of 36 characters; the header shows no send levels (the mixer does); `M` and `S` are the only parts of a header
that act on a click of their own.

## 3. Context

`crates/ff-ui/src/track_list.rs:20–52` builds one selectable button from a name group and a settings group.
The name group repeats `t1` for the default name. Settings append pan, `M` and `S` to the volume. e05s07
also dims inaudible rows. A row is three text rows high (`crates/ff-ui/src/timeline.rs:15`), so two lines of
text fit. Clicking a row arms the track (`crates/ff-ui/src/app.rs:448`).

Purpose and contract of the header row: `track_list::draw` lays a row out in fixed columns and reports what was
clicked. Contract: each row still has one accessible label that starts with `{mark} {id} ` and holds every value
the row shows, so tests and screen readers find a row the way they do today.

Files touched: `crates/ff-ui/src/track_list.rs`, `crates/ff-ui/src/app.rs` (the caller: palette, recording flag,
the click result), `crates/ff-ui/src/mixer_view.rs` (its `M` and `S` drawn by the shared cell),
`crates/ff-ui/tests/{track_header.rs (new), track_list_mixer.rs}`, `tools/shot/headers.scene` (new), `README.md`.

No new external packages.

### Dependents

- Rows are found by label in 19 places: `get_by_label_contains("t1 ")`, `"> t1 "`, `"t10 "` and the like in
  `crates/ff-ui/tests/timeline.rs:47–58, 194–220`, `crates/ff-ui/tests/timeline_cursor.rs:96, 165, 255–257,
  280–304, 337`, `crates/ff-ui/tests/shell.rs:43–59` and `lane_y` in
  `crates/ff-ui/tests/timeline_mouse.rs:34–38`, which also uses the row's rectangle for its height. The label
  keeps its prefix and the row its rectangle; the `M` and `S` cells are labelled exactly `mute t1` and `solo t1`
  without a trailing space, so those row queries do not match.
- `crates/ff-ui/tests/track_list_mixer.rs:13–67` finds the `t2 ` text prefix for its opacity test and a single
  galley line ending in `30L S`. Match the new exact `t2` text and find the pan and solo cells separately;
  keep `get_by_label_contains("30L S")` working.
- `track_list::draw` has one caller, `crates/ff-ui/src/app.rs:448`; its return value changes from the clicked
  track to what was clicked on it.
- e05s07's mixer strips have clickable `M` and `S` (`crates/ff-ui/tests/mixer_mouse.rs`); they keep their
  behaviour and labels and take the shared look.
- e06s08 adds a meter at the right edge of each row and narrows the columns by its width.

## 5. Requirements

#### MODIFIED: The row's layout

**Before:** one line of text, `> t1 t1  [init]  +0.0 dB  C M S`, each part following the last.

**After:** two lines of text, centred together in the row, in columns that are the same on every row:

- Line 1, from the left: the stripe (e06s02), the arm mark `>` (one character), the ID (four characters), the
  name (the rest, cut with `…`), then at the right the `M` cell and the `S` cell, each two characters wide with
  one character between them and one after.
- Line 2: the instrument under the ID and name, in `dark_foreground`, without brackets (`audio` for an audio
  track), cut with `…`; then at the right the volume, right-aligned in eight characters (`+0.0 dB`,
  `-12.5 dB`), and the pan, right-aligned in five (`C`, `30L`, `100R`).
- The name is left out when it equals the ID, so an unnamed track reads `t1` once.
- The armed row is filled with `selection`, the row under the pointer with `lighter_background`, as the button
  did; a track that is not audible has its text dimmed as e05s07 does.
- The row's accessible label is `"{mark} {id} {name}  {instrument}  {volume:+.1} dB  {pan}"` followed by ` M`
  when muted and ` S` when soloed, with the name left out when it equals the ID.

#### ADDED: Mute and solo cells

- One function draws a cell for the header and for the mixer strip: off, the letter in `muted` on no fill; on,
  the letter in `on(fill)` on a fill of `yellow` for `M` and `green` for `S`.
- The cells keep their place whether on or off. Lit marker fills stay at full colour even on a dimmed row.

#### ADDED: Clicking `M` or `S` in a header (extra, can be struck)

Clicking a header's `M` sends `track mute <id>` and clicking `S` sends `track solo <id>`, each one command and
one undo step, and neither arms the track. Clicking anywhere else in the row arms it, as today.

#### ADDED: A record mark (extra, can be struck)

While the session is recording, the armed row's `>` is replaced by a filled square of `red`, 6 px on a side,
centred in the mark's column. The accessible label keeps `>`.

#### ADDED: A hint in an empty project (extra, can be struck)

With no tracks, the first row reads `A adds a track` in `dark_foreground`.

#### MODIFIED: Documents

**Before:** README.md's window section shows the one-line row.

**After:** it describes the two-line header and the two clicks.

## 17. Acceptance

The targeted tests below pass and the pull request's full `ci` check is green.

Checked by tests in `crates/ff-ui/tests/track_header.rs` (new), using the kittest fixture:

- A new track's row holds the text `t1` once and `init` without brackets; after `track rename t1 Bass` it holds
  `Bass` between the ID and the cells, and the label reads `> t1 Bass  init  +0.0 dB  C`.
- With three tracks at volumes 0, -12.5 and -3, and pans 0, -0.3 and 1, the three volume texts end at the same
  x and the three pan texts end at the same x; the `M` cells share an x and the `S` cells share an x.
- After `track mute t1` the `M` cell has a `yellow` fill and the other rows' cells have none; after `track solo
  t2` its `S` cell has a `green` fill; no text in any row moved.
- Clicking the cell labelled `mute t2` mutes `t2`, adds one undo step and leaves `t1` armed; the same for
  `solo t2`; clicking the row elsewhere arms `t2`.
- A name of 40 characters is drawn cut, ending in `…`, and does not reach the `M` cell.
- After `record`, the armed row holds a 6-px `red` square and no `>` text; after `stop` the `>` is back.
- A project with no tracks shows `A adds a track`.
- An audio track's second line reads `audio`.

The existing tests in `crates/ff-ui/tests/{track_list_mixer.rs, shell.rs, timeline.rs, timeline_cursor.rs,
timeline_mouse.rs, mixer_mouse.rs}` pass; the mixer's cells take the same fills.

Checked by `bash tools/shot.sh headers` (`tools/shot/headers.scene`: four tracks, `t2` and `t3` removed so the
track colours are blue and magenta; `t1` renamed, panned to -0.3 and soloed; `t4` muted at -12.5 dB): in both
themes the picture has `yellow`, `green` and `blue`. Look at both pictures: the columns line up, `t4` reads its
ID once beside a dimmed magenta stripe, and both active cells are readable.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --locked --test track_header --test track_list_mixer --test mixer_mouse --test shell --test timeline --test timeline_cursor --test timeline_mouse
bash tools/shot.sh headers
```
