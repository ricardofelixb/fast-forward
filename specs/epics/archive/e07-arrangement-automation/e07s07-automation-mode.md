# e07s07 — Automation mode shows envelopes over the clips

## 1. Story

As a musician, I press `E` in the arrangement and see each track's envelope drawn over its dimmed clips, choose
which control I am looking at, and read the value at the cursor, so that I can see a fade or a sweep against the
song.

## 2. Type, risk, context

- Type: feature (display). Risk: P2. BCPs: 5.
- Depends on: e07s06 (through it: lanes, `off` and `unresolved` status, `automation targets`), e06s01
  (`tools/shot.sh`), e06s02 (`Palette::mix`), e06s05 (track header columns).
- Shared reference: `scope.yaml` (decisions on drawing inside the row and on keys), `ableton-reference.md`
  rows 3–6 and 18.

Accepted limits: one envelope per track is visible at a time; there are no extra lanes under a track; the mode
and the chosen targets are not saved; nothing can be edited in the mode until e07s08; outside the mode only a
volume lane is marked, in the track header; the mixer and the patch panel show base values; the scene has no
mouse.

## 3. Context

`App::arrangement` (`crates/ff-ui/src/app.rs:457`) gives headers, hit tests and paint one row height and one
visible slice of tracks. `Timeline::draw` (`crates/ff-ui/src/timeline/paint.rs`) paints the ruler, the grid,
each row's clips, the cursor and the playhead. The track header shows the volume as text
(`crates/ff-ui/src/track_list.rs:85`). `E` and `V` are free in the timeline (`crates/ff-ui/src/keys.rs`); `A`,
Live's key, adds a track.

Purpose and contract of the envelope geometry: one function maps a target's value to a y inside a track row
and back, and a lane to the polyline for the visible beats. Contract: 3 px below the row's top is the
target's maximum and 3 px above its bottom the minimum; `linear` targets map evenly and `exponential` ones by
ratio; the polyline holds the first value to the left edge and the last to the right edge. Paint here, keys in
e07s08 and the mouse in e07s09 all use it.

Files touched: `crates/ff-ui/src/{timeline.rs, timeline/automation.rs (new), timeline/paint.rs, track_list.rs,
keys.rs, keys/help.rs, app.rs}`, `crates/ff-ui/tests/automation_view.rs (new)`, `tools/shot/automation.scene
(new)`, `README.md`.

No new external packages.

### Dependents

- `App::arrangement` shares one fixed row height and visible track slice across headers, hit-testing and
  paint; extra subrows would affect all three (`crates/ff-ui/src/app.rs:457`, `:1135`). This story adds no row
  and changes no row height; grid alignment (`crates/ff-ui/tests/timeline_grid.rs:110`) stays green.
- Mixer controls and patch nudges read base values and send static edits
  (`crates/ff-ui/src/mixer_view/controls.rs:99`, `crates/ff-ui/src/patch_panel.rs:82`; covered by
  `crates/ff-ui/tests/mixer_mouse.rs:69` and `crates/ff-ui/tests/patch_nudge.rs:35`). They are not changed.
- Tests that find clip blocks by the track colour (`crates/ff-ui/tests/{timeline.rs, timeline_clips.rs,
  timeline_mouse.rs, timeline_audio.rs}`) run with the mode off and must see the same shapes as before.
- `crates/ff-ui/tests/timeline_speed.rs` keeps its 4 ms paint bound with the mode on.
- `crates/ff-ui/tests/track_header.rs` checks header columns: the volume text keeps its place and only its
  colour changes.
- The help overlay is built from the key tables (`crates/ff-ui/src/keys/help.rs`); `tools/shot/keys.scene`
  shows it and may need its expectation checked. e08 adds piano-roll rows to the same tables.
- Untested before this story: any drawing of lane data.

## 5. Requirements

#### ADDED: Automation mode

- With the timeline focused, `E` switches automation mode on and off. Esc also leaves it. The mode starts off.
- While it is on, every visible track row shows the envelope of that track's shown target. The shown target
  is `volume` until changed; `V` moves the armed track's shown target to the next of: its targets in
  `automation targets` order, then any stored lane that does not resolve.
- Clips are drawn dimmed: each fill is `mix(its colour, 0.35)`, labels and the notes inside are drawn in
  `muted`, and the selected clip has no outline. Clip keys do nothing in the mode (e07s08 gives them new
  meanings); `P`, zoom, scrolling, `J`/`K` and every key outside the timeline tables work as before.

#### ADDED: The envelope

- An enabled lane is a 1 px line in `red` through its points, with the holds drawn to both edges, and a filled
  5 × 5 px `red` square at each point. A lane that is off is drawn the same way in `muted`.
- A track with no lane for the shown target has a 1 px `muted` line at the target's base value and no squares.
- An unresolved shown target draws no line.
- The envelope is clipped to its row and drawn above the clips and grid and below the playhead.

#### ADDED: The readout

In the mode, the armed track's row has a readout at the top left of the lane, in `foreground` on a
`background` plate: the shown target and its value at the bar cursor, formatted `volume -12.0 dB` or
`filter1.cutoff 1250 Hz`, followed by ` off` for a lane that is off, or `filter1.cutoff unresolved`. Without a
lane it shows the base value.

#### MODIFIED: Track header

**Before:** the volume text is drawn in the row's text colour.

**After:** while the track has an enabled `volume` lane the volume text is drawn in `red`, in and out of the
mode. The text still shows the base volume.

#### MODIFIED: Help and documents

**Before:** the help overlay and README.md list no automation keys.

**After:** the timeline section of both lists `E` "Automation mode" and `V` "Next automation target".

## 17. Acceptance

The targeted tests below pass and the pull request's full `ci` check is green.

Checked by tests in `crates/ff-ui/tests/automation_view.rs` (new), using the kittest fixture:

- With the mode off and a volume lane on t1, the frame has no `red` line in the lanes and the clip shapes
  equal those of the same project without the lane; t1's header volume text is `red` and t2's is not.
- After `E`, t1's row has a `red` polyline whose end points are at the y for 0 dB at beat 0 and for −60 dB at
  beat 32 and whose point squares are 5 × 5; t2's row has a `muted` line at the y of its base volume; clip
  fills are the dimmed colours; `E` again restores the first frame.
- Scrolled so beat 0 is off-screen, the line starts at the left edge at the interpolated y; past the last
  point it runs level to the right edge.
- After `automation enable t1 volume off` the line and squares are `muted` and the header text is not `red`.
- With t1 armed, `V` shows `filter1.cutoff`: the line for 200 → 8000 Hz crosses the row's middle at the beat
  where the value is `sqrt(20 × 20000)`, and the readout reads `filter1.cutoff` with the value at the cursor;
  `V` again returns to `volume`. t2's shown target does not change.
- With a lane whose block is gone, `V` reaches it and the readout reads `filter1.cutoff unresolved`.
- An edit from outside (`automation set` through the session) appears on the next frame.
- In the mode, `Delete`, `D` and `Shift+Right` change nothing in the project.
- The help overlay lists the two keys.

`crates/ff-ui/tests/timeline_speed.rs` passes with one more case: the mode on and a 64-point lane on each of
its tracks.

Checked by `bash tools/shot.sh automation` (`tools/shot/automation.scene`: two tracks with looped clips, a
volume fade on t1, the timeline focused, `key e`): in both themes the picture has at least 60 pixels of `red`
and at least 60 of `muted`. Both pictures are looked at: the line is sharp, sits over the dimmed clips, and the
readout is readable.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --locked --test automation_view --test timeline --test timeline_clips --test track_header --test timeline_keys
cargo test -p ff-ui --locked --release --test timeline_speed
bash tools/shot.sh automation
```
