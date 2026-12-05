# e03s08 — Arrange clips from the keyboard

## 1. Story

As a person at the keyboard, with the timeline focused, I add a clip with Enter, move it with Shift and the
arrows, duplicate it with `D`, loop it with `.`, change its length with Alt and the arrows and remove it with
Delete, so that I lay out a song without typing a command or touching the mouse. Every key sends the same
command an agent would, and one undo takes it back.

## 2. Type, risk, context

- Type: feature in the window. Risk: P1. BCPs: 5.
- Depends on: e03s07.
- Shared reference: `specs/epics/e03-clips-and-timeline/architecture.md` §5, §6.

Accepted limits: one clip at a time, the one under the cursor; steps are whole bars; a key whose command the
session refuses (for example a move into another clip) changes nothing and shows the command's error in the
status line, the timeline does not look for the next free place; no copy to another track from the keyboard
(move the copy with Shift+Up or Down).

## 3. Context

After e03s07 the timeline has a bar cursor and knows the clip under it, and `crates/ff-ui/src/timeline/input.rs`
handles cursor, zoom and seek. The clip commands exist since e03s02 to e03s04. This story maps keys to those
commands. The window sends commands through `App::command` (`crates/ff-ui/src/app.rs`), which shows a refusal in
the status line, as the piano roll's edits do (`App::apply_roll`).

Purpose of the code it changes, and who calls it: `timeline/input.rs` turns a key into at most one project
command plus a cursor change; `App::keys` calls it when the timeline has focus, before the global keys, so that
Delete here does not reach the global "remove track". Contract: the cursor moves only after the command
succeeded; the chosen clip is always derived from the cursor and the fresh snapshot, never remembered.

Files touched: `crates/ff-ui/src/{app.rs, keys.rs}`, `crates/ff-ui/src/timeline/input.rs`, new
`crates/ff-ui/tests/timeline_keys.rs`, `README.md`.

No new external packages.

### Dependents (from the impact map)

- `crates/ff-ui/src/app.rs:377–434` (key routing by focus) and `crates/ff-ui/src/keys.rs` (`KEYS`,
  `shortcut_commands`, help text). `crates/ff-ui/tests/shell.rs` checks that every command a shortcut sends is
  in the registry (`shortcut_commands`); the clip commands sent here join that list.
- Global Delete removes the selected track (`KEYS`, `Action::Track("track remove")`). With the timeline focused
  Delete and Backspace belong to the timeline, also when no clip is under the cursor. A test pins that the
  track survives.
- A parallel branch may reshape the key tables in `crates/ff-ui/src/keys.rs`; add rows in the shape they have.
- e02 uses key `B`. No key here is `B`.

## 5. Requirements

#### ADDED: Clip keys in the timeline (`ff-ui`)

**Before:** with the timeline focused, only the cursor, zoom and seek keys do something there.

**After:** with the timeline focused, *clip* being the one under the cursor on the selected track:

| Key | Sends | Then |
| --- | --- | --- |
| Enter, no clip | `clip add <track> <bar start> 4` | the new clip is under the cursor |
| Enter, on a clip | nothing | focus goes to the piano roll |
| Shift+Left / Right | `clip move <clip> <start ∓ 4>` | cursor moves a bar with it; at beat 0 Shift+Left sends nothing |
| Shift+Up / Down | `clip move <clip> <start> --track <neighbor>`, then `track arm <neighbor>` | cursor stays on the clip; on the first or last track nothing is sent |
| D | `clip copy <clip> <end of its span>` | cursor goes to the copy's first bar |
| Alt+Left / Right | `clip length <clip> <length ∓ 4>` | at a length of 4 beats or less Alt+Left sends nothing |
| , / . | `clip loop <clip> <loops ∓ 1>` | at 1 `,` sends nothing; at 1000 `.` sends nothing |
| Delete, Backspace | `clip remove <clip>` | cursor stays; with no clip nothing is sent |
| Shift+L | `loop set <start> <end of span>` | the song loop region is the clip's span |

With no clip under the cursor every key but Enter sends nothing. Each key that sends is one undo step
(`track arm` is session state and not an undo step). A refused command shows its message in the status line and
neither the project nor the cursor changes. `Ctrl+Z` and `Ctrl+Shift+Z` work as everywhere.

#### MODIFIED: Help and documents

**Before:** the help overlay and the README list the timeline's cursor keys.

**After:** they also list the keys above, and the README's walkthrough builds a short arrangement with them.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked with `egui_kittest` and a real session (`crates/ff-ui/tests/timeline_keys.rs`), each from a session
with two tracks and the timeline focused:

- Enter on bar 1 of an empty track gives clip `c1` from beat 0 with length 4. Enter again moves focus to the
  piano roll and adds nothing.
- Right, Right, Enter gives a clip from beat 8.
- With `c1` at 0–4: Shift+Right makes it 4–8 and the header reads `bar 2  c1`; Shift+Left twice leaves it at
  0–4 with exactly two undo steps added in total.
- With `c1` at 0–4 and `c2` at 4–8: Shift+Right on `c1` changes nothing and the status line contains the
  `clip_overlap` message naming `c2`.
- Shift+Down moves `c1` to `t2`, arms `t2`, and one `undo` puts the clip back on `t1`. Shift+Up on the first
  track sends nothing.
- `D` on `c1` (0–4, with two notes) gives `c2` at 4–8 with two notes of new IDs; the header reads `bar 2  c2`.
  `D` three times in a row gives clips at 4, 8 and 12.
- `.` twice makes `loops` 3; `,` three times leaves it at 1 with two undo steps for the two that changed it.
- Alt+Right makes the length 8; Alt+Left twice leaves it at 4. Alt+Left on a clip with a note in its last bar
  shows the `clip_too_short` message and changes nothing.
- Delete removes the clip; Delete again changes nothing and the session still has two tracks. Backspace does
  the same as Delete.
- Shift+L on a clip at 8–12 with `loops` 2 sets the song loop region to beats 8 to 16.
- With the track list focused, Delete still removes the selected track, and `D`, `,`, `.` send nothing.
- Every command name these keys send is returned by `shortcut_commands()` and is in the registry.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo test -p ff-ui --locked --test timeline_keys --test timeline_cursor --test shell
```
