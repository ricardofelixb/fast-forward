# e08s05: Copy and paste the selection in the roll

## 1. Story

As someone building a part in the piano roll, I can select a phrase, press Ctrl+C, move the cursor (or open another clip) and press Ctrl+V to get the phrase again there, already selected so I can move or transpose it.

## 2. Type, risk, context

Feature, P2, 3 BCPs. Depends on e08s03 for `note copy` and runs after e08s04, which edits the same files.

Accepted limits: the roll remembers which notes were copied, not their contents, so notes deleted before the paste are left out and a paste after all of them are gone does nothing. Nothing goes to or comes from the system clipboard. No cut, no duplicate, no Ctrl+drag copy. A paste that would not fit the clip is refused with a message rather than trimmed.

## 3. Context and dependents

What Ableton Live does (Live 12 manual, [Editing MIDI](https://www.ableton.com/en/live-manual/12/editing-midi/), "Selecting Notes and Timespan" and "Moving Notes"): clicking "selects a point in time, represented by a flashing insert marker", which the left and right arrow keys move "according to the grid settings". "Notes in the clipboard will be pasted starting at the location of the insert marker." Pitches are kept; the marker has no pitch. Multiple notes are selected by dragging, with Shift to add, and Ctrl+A selects all.

| Live | Fast Forward | |
| --- | --- | --- |
| Ctrl+C copies the selected notes | Ctrl+C remembers the selected note IDs | match in use; simpler inside |
| Ctrl+V pastes at the insert marker | Ctrl+V pastes at the roll cursor's beat | match |
| Insert marker moves by grid with the arrows | the roll cursor already does | match |
| Pitches kept; marker pitch ignored | pitches kept; cursor row ignored | match |
| Clipboard holds the notes themselves, and works across Sets | holds IDs of notes in this project | simpler |
| Paste trims or overwrites overlapped notes | existing notes untouched | simpler |
| Cut, Duplicate, Ctrl+drag | none | deferred |

Code this builds on:

- `crates/ff-ui/src/piano_roll.rs`: `Roll { editors, active }` holds one `Editor` per track; `Editor.cursor: (f64, u8)` is beat and pitch, bounded to `Editor.range` (the first pass of a repeated clip); `Editor.clip` is the open clip's ID; `Roll::committed(track, length, reply)` (:120) selects `reply["note"]`.
- `crates/ff-ui/src/piano_roll/input.rs`: `pressed` (:51–101) reads `Event::Key` only. egui-winit turns Ctrl+C and Ctrl+V into `Event::Copy` and `Event::Paste(_)` and does not send the key events, so `pressed` must map those two events (and ignore the pasted text). Check this against the egui version in `Cargo.lock` with the kittest harness before choosing; if the harness delivers key events instead, accept both forms.
- `crates/ff-ui/src/app.rs`: `roll_keys` (:854), `apply_roll` (:1099–1111), `roll_target` (:1091). Global bare `C` toggles the click (`crates/ff-ui/src/keys.rs:146–151`) and must not fire on Ctrl+C.

Contracts to keep: `Enter` still selects the single added note through `reply["note"]`; selection pruning in `Editor::sync`; text fields (the `:` prompt, rename) keep normal copy and paste because roll keys are only read while the roll has focus and no overlay is open (`modal_or_drag_input`, `crates/ff-ui/src/app.rs:757`).

Files: `crates/ff-ui/src/piano_roll.rs`, `crates/ff-ui/src/piano_roll/input.rs`, `crates/ff-ui/src/app.rs`, `crates/ff-ui/src/keys/help.rs`, `crates/ff-ui/tests/piano_roll_clipboard.rs` (new), `README.md`. No new packages.

### Dependents (from the impact map)

- `App::apply_roll` is the only place a roll edit's reply is read; it passes the reply to `Roll::committed`. Extend that one path to read `reply["notes"]`.
- e03s10's rule that the selection holds only the open clip's notes: after a paste into another clip the selection is that clip's new notes, which keeps the rule.
- Untested today and mattering here: copy and paste events in the window. No test sends `Event::Copy` or `Event::Paste`; this story adds the first, including that the prompt still receives pasted text.

## 5. Requirements

#### ADDED: Ctrl+C remembers the selection

With the roll focused and notes selected, Ctrl+C stores their IDs on `Roll` (shared by all tracks' editors), replacing what was stored. The status line reads `Copied 3 notes.` Nothing is sent to the session and no undo step is made. With nothing selected the stored notes are kept and the status line reads `Select notes first (Ctrl+A selects the clip).`

#### ADDED: Ctrl+V pastes at the cursor

Ctrl+V first drops stored IDs that no longer exist in the project. If none remain the status line reads `Nothing to paste.` and nothing is sent. Otherwise it sends one `Command::NoteCopy` with the stored IDs, `to` = the cursor beat and `clip` = the open clip. On success the new notes (`reply["notes"]`) become the selection and the status line reads `Pasted 3 notes.` The stored IDs stay, so Ctrl+V can be pressed again after moving the cursor. If the command fails (the phrase runs past the first pass of a repeated clip, or into the next clip), its error shows in the status line as other failed edits do and nothing changes. With no clip open, Ctrl+V does nothing.

The paste works across clips and across note tracks: copy in one clip, open another with Enter from the timeline, paste.

#### ADDED: Help and README

Rows `Ctrl+C  Copy selected notes` and `Ctrl+V  Paste at the cursor` in `ROLL_KEYS` and the README roll table, with one sentence on the first-pass limit.

## 17. Acceptance

`crates/ff-ui/tests/piano_roll_clipboard.rs`:

- select two notes, Ctrl+C, move the cursor four grid steps, Ctrl+V: two new notes with fresh IDs start at the cursor with the original spacing, pitch, length and velocity; they are the selection; one undo step was added and one Ctrl+Z removes both;
- Ctrl+V twice at two cursor positions makes two sets of copies with four distinct new IDs;
- Ctrl+C adds no undo step and does not toggle the click; the session's dirty flag is unchanged by it;
- delete one copied note, then Ctrl+V: only the surviving note is pasted; delete both: `Nothing to paste.` and no undo step;
- in a clip repeated three times, a paste that would start a copy past the first pass shows the command's error and adds nothing;
- copy in a clip on t1, open a clip on t2, Ctrl+V: the copies are in t2's clip;
- with the `:` prompt open, pasted text goes into the prompt and no note is copied.

`crates/ff-ui/tests/shell.rs` still passes with the new help rows.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --locked --test piano_roll_clipboard --test piano_roll_keys --test piano_roll_timing --test prompt --test shell
```
