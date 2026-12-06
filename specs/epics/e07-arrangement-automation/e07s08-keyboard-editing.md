# e07s08 — Edit breakpoints with the keyboard

## 1. Story

As a musician, in automation mode I walk along the envelope, add a breakpoint, raise or lower it, slide it in
time, type an exact value, remove it, and switch the lane off, all from the keyboard and each undone with
Ctrl+Z, so that I can shape a fade without leaving the arrangement.

## 2. Type, risk, context

- Type: feature (input). Risk: P2. BCPs: 5.
- Depends on: e07s07 (the mode, shown target, geometry and readout).
- Shared reference: `scope.yaml` (decision "Keys follow the existing vocabulary"), `ableton-reference.md` rows
  7–11, 16 and 17.

Accepted limits: one breakpoint is edited at a time, with no range selection; a breakpoint stops one tick short
of its neighbour instead of removing it; steps are fixed (1 dB or 1 semitone, a tenth with Shift); curves and
drawn steps are not available.

## 3. Context

Timeline keys are rows of `TIMELINE_KEYS` with a `TimelineShortcut` (`crates/ff-ui/src/keys.rs`), handled in
`crates/ff-ui/src/timeline/input.rs`, which answers with `TimelineAction::{Run(Request, AfterCommand),
Prompt(String, Option<String>), Refused, …}`. The timeline's cursor is a bar. e07s07 made clip keys inert in the
mode.

Purpose and contract of the automation cursor: in the mode the timeline has a cursor at a beat, on the armed
track's shown target. Contract: it starts at the bar cursor's first beat; "the point at the cursor" is the
lane's point on exactly that tick, if any; every edit key acts on that point or creates one there; on leaving
the mode the bar cursor is the bar that holds it.

Files touched: `crates/ff-ui/src/{keys.rs, keys/help.rs, timeline.rs, timeline/automation.rs, timeline/input.rs,
timeline/paint.rs}`, `crates/ff-ui/tests/automation_keys.rs (new)`, `tools/shot/automation-keys.scene (new)`,
`README.md`.

No new external packages.

### Dependents

- The window builds typed `Command` values and sends them to the session, the same as the CLI
  (`crates/ff-engine/src/session.rs:573`); there is no window-only edit. Every key below ends in one command
  from e07s01, e07s04 or e07s05, so undo, live sound and saving need nothing new here.
- `Up`/`Down` are in `TRACK_KEYS` as track selection beside `J`/`K`. In the mode they change the value and
  `J`/`K` alone change the track; out of the mode nothing changes. `crates/ff-ui/tests/timeline_keys.rs` and
  `timeline_cursor.rs` run with the mode off and stay green.
- `G` (audio gain), `,`/`.` (repeat), Shift+arrows (move clip), Alt+arrows (resize), `Delete` and `Enter` are
  clip keys out of the mode; their rows and tests are unchanged.
- The prompt parses registry commands (`crates/ff-core/src/registry.rs:621`); the prefilled text must parse.
- The help overlay is built from the key tables; e08 adds piano-roll rows to the same file.
- Untested before this story: point editing in the window.

## 5. Requirements

#### ADDED: Keys in automation mode (timeline focused)

| Key | Does | Command |
|---|---|---|
| Left / Right | Cursor one bar | none |
| Alt+Left / Alt+Right | Cursor one beat | none |
| `,` / `.` | Cursor to the previous / next point of the lane | none |
| Enter | Adds a point at the cursor with the envelope's value there (the base value without a lane) | `automation set` |
| Up / Down | Raises / lowers the point at the cursor by 1 dB or 1 semitone; without a point, adds one at the envelope's value plus the step | `automation move --value` or `automation set` |
| Shift+Up / Shift+Down | The same by 0.1 dB or 10 cents | the same |
| Shift+Left / Shift+Right | Moves the point at the cursor one bar; the cursor follows | `automation move --to` |
| Alt+Shift+Left / Alt+Shift+Right | The same by one beat | the same |
| `G` | Opens the prompt with `automation set <track> <target> <beat> ` to type a value | prompt |
| Delete / Backspace | Removes the point at the cursor | `automation remove` |
| Ctrl+Backspace | Removes the lane | `automation clear` |
| `U` | Switches the lane off or on | `automation enable` |

- Each key press that edits is one command and one undo step. Ctrl+Z and Ctrl+Shift+Z work in the mode.
- A value step stops at the target's range; a time move stops at beat 0 and one tick short of the next or
  previous point. A press that would do nothing (no point to remove or move, no lane to clear or switch, Enter
  on a point, a step at the limit, an unresolved target) is refused the way the timeline refuses today, and
  sends no command.
- The cursor is drawn as the existing cursor line at its beat; the point at the cursor has a 1 px `foreground`
  outline around its square. The readout shows the value at the cursor's beat.
- The view scrolls to keep the cursor visible, as the bar cursor does.

#### MODIFIED: Help and documents

**Before:** help and README.md list `E` and `V`.

**After:** both have an "Automation" group with the rows above.

## 17. Acceptance

The targeted tests below pass and the pull request's full `ci` check is green.

Checked by tests in `crates/ff-ui/tests/automation_keys.rs` (new), using the kittest fixture and reading the
project from the session after each key:

- `E`, Enter at bar 1 adds a point at beat 0 with the track's base volume; Right ×8, Enter, Down ×3 gives a
  second point at beat 32 three dB lower; the readout shows each value; Ctrl+Z ×5 removes them step by step.
- Down on a beat without a point adds one a step below the envelope's value there, as one undo step.
- Shift+Down changes the value by 0.1 dB; on `filter1.cutoff`, Up multiplies the value by `2^(1/12)` and
  Shift+Up by `2^(1/120)`.
- At −60 dB, Down sends no command; at 6 dB, Up sends none.
- `,` and `.` land on each point in order and stop at the ends; Alt+Right moves one beat.
- Shift+Right moves the point one bar and the cursor with it; next to a neighbour it stops one tick short and a
  further press sends no command; Alt+Shift+Left moves one beat; at beat 0 Shift+Left sends none.
- `G` opens the prompt holding `automation set t1 volume 32 `; typing `-48` and Enter sets the value.
- Delete removes the point at the cursor and, for the last one, the lane; Ctrl+Backspace removes a lane with
  three points in one undo step.
- `U` switches the lane off (the line turns `muted`) and on.
- `J` arms the next track and the keys then edit that track's shown target; Up does not change the track.
- Esc leaves the mode with the bar cursor on the bar of the automation cursor, and clip keys work again.
- With the prompt open, none of the keys edits.
- The help overlay lists the Automation group.

Checked by `bash tools/shot.sh automation automation-keys` (`tools/shot/automation-keys.scene`: one track, no
lane, `key e`, Enter, eight `key Right`, Enter, then twenty `key Down` lines, with the key names `tools/shot.sh` takes): in both themes the
picture has at least 60 pixels of `red`, so the fade was made by keys alone. Both pictures are looked at: the
outlined point and the cursor are clear.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --locked --test automation_keys --test automation_view --test timeline_keys --test timeline_cursor
bash tools/shot.sh automation automation-keys
```
