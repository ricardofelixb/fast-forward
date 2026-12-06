# e06s07: A status line in groups

## 1. Story

As someone playing or editing a song, I can glance at the top line and find the transport, position, tempo and session state without the groups moving as numbers change.

## 2. Type, risk, context

Feature, P2, 3 BCPs. Depends on e06s01 for screenshots, e04s06 for the missing-audio warning and e05s06 for the master meter and limiter readout. Runs beside e06s02 and e06s04.

Accepted limits: the top bar stays one text line. Optional groups drop at narrow widths; complete state remains available through the existing commands. Beat lamps use four quarter-note beats per bar. No controls are added.

## 3. Context and dependents

`transport_bar::draw` in `crates/ff-ui/src/transport_bar.rs:7–44` draws the top panel from `Status` and the e05s05 meter reading. PLAY is already green and REC red; STOP uses the default text colour. The position and numbers are variable-width. The function also draws missing-audio alerts, the master meter and limiter. Its caller `App::draw` in `crates/ff-ui/src/app.rs:234–266` reserves the same height as the bottom prompt/status panel, which stays unchanged. `Status` carries `name` and `dirty`; use them rather than the file path or a new model field.

- `crates/ff-ui/tests/shell.rs::keyboard_and_other_clients_change_the_same_project` locates `Master meter` by accessibility label and expects it in the top panel. Keep that label and horizontal orientation.
- `crates/ff-ui/tests/mixer_view.rs` exercises the drawer and limiter; top bar changes must not affect drawer height, focus or mixer labels. e06s09 replaces the master meter's data, not its slot.
- `crates/ff-ui/src/app.rs::status_line` is the bottom prompt/message line, not this module's caller. Keep its contents and shortcuts. e06s10 colours REC via a draw input without changing group positions.

Files: `crates/ff-ui/src/transport_bar.rs`, `crates/ff-ui/tests/status_line.rs` (new), `tools/shot/status.scene` (new), `README.md`. No new packages.

## 5. Requirements

#### MODIFIED: Transport bar layout and state

**Before:** a flow of individual labels, including optional loop, missing-audio and limiter labels.

**After:** use one monospace row with muted vertical separators. Left to right: state and beat lamps, position and tempo, loop/click/arm, project name, then warning and master readouts. Reserve the master slot at the right before laying out left groups. Keep the missing-audio warning red and the limiter reduction yellow. Show `PLAY` green or `STOP` accent, always with a reserved cell for `REC` in red when recording. Use text as well as colour for state.

Reserve fixed cells for bar.beat, total beats and BPM, right-align numbers, and show `…` on overflow rather than shifting a group. Test with 1- to 4-digit bar numbers and supported tempo extremes. Fit whole optional groups without wrapping; drop project, then loop/click/arm, then total beats if space runs out. In the space left for the project, truncate the name on a character boundary and reserve its final cell for `*`. At widths too small for state, position, a warning and the master meter together, clip trailing text within its slot; never overlap groups. The window title and lower prompt stay as-is.

#### ADDED: Beat lamps and project name, both optional

Four square, single-character-wide filled beat lamps in `selection`; while playing, use `green` on the current beat, or `red` while recording. All are unlit when stopped. Show the project name and add `*` when `status.dirty`. Requests to repaint come from existing transport and session updates.

## 17. Acceptance

Use a fixed `Status` in `status_line.rs` tests. Check unchanged x positions from beat 3 to beat 40 and to a four-digit bar, from STOP to PLAY to REC, and under a tempo change. Check state and lamp colours, and that lamps turn off when stopped. A long Unicode project name does not push the master meter away or hide its `*`. Shrink the harness and check the documented group priority, no overlap and no wrap. Missing-audio text and limiter reduction remain visible when there is room. Run `shell` and `mixer_view` regressions.

`status.scene`: add a note track to mark the project dirty, turn click on, enable a 4-bar loop and start playback. Check for `green` and `selection` in both themes; look for spaced groups, green PLAY, a lit beat, the unsaved mark and the horizontal master meter. Unit tests, not the screenshots, pin the exact beat.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --locked --test status_line --test shell --test mixer_view
bash tools/shot.sh status
```
