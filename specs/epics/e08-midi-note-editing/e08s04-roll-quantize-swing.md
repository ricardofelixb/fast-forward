# e08s04: Quantize and swing the selection from the roll

## 1. Story

As someone editing in the piano roll, I can select notes and press Ctrl+U to snap them to the grid I'm looking at, or G and Shift+G to dial swing up and down while I listen, and undo either with one Ctrl+Z.

## 2. Type, risk, context

Feature, P2, 3 BCPs. Depends on e08s01 and e08s02. First of three stories that add to the roll's input code; e08s05 follows it.

Accepted limits: Ctrl+U always quantizes at 100% to the roll's grid; partial strength is typed (`:` then `note quantize ... --amount 50`). There is no settings dialog. The swing amount shown is what the roll last sent, not a reading of the notes. With nothing selected the keys only say so; they do not fall back to the whole clip.

## 3. Context and dependents

What Ableton Live does (Live 12 manual, [Editing MIDI, "Quantizing Notes"](https://www.ableton.com/en/live-manual/12/editing-midi/); [Live Keyboard Shortcuts, "Clip View MIDI Note Editor"](https://www.ableton.com/en/live-manual/12/live-keyboard-shortcuts/); [Using Grooves, "Adjusting Groove Parameters"](https://www.ableton.com/en/live-manual/12/using-grooves/)): "selecting a note or notes and choosing the Quantize command from the Edit menu, or using the Ctrl U ... shortcut" quantizes with the last settings; Ctrl+Shift+U opens the settings (grid or a chosen value, start/end, amount). Groove parameters "can be modified in real time": the user moves Timing while the clip plays and hears the swing change.

| Live | Fast Forward | |
| --- | --- | --- |
| Ctrl+U quantizes the selected notes | Ctrl+U sends `note quantize` for the selection | match |
| Uses remembered settings, which can be "current grid" | always the roll's grid (`[` and `]` change it), 100% | simpler |
| Ctrl+Shift+U settings dialog | none; type the command for other values | deferred |
| Timing slider adjusted while listening | G / Shift+G step the amount by 10 and re-apply | simpler |
| Groove acts on the whole clip | acts on the selection; Ctrl+A selects the clip | simpler |

Code this builds on:

- `crates/ff-ui/src/piano_roll/input.rs`: `KeyAction` and `pressed` (:36–101) map keys; Ctrl combinations are matched at :82–89. `Editor::keyboard` (:105) returns `EditResult`; `Editor::selection(notes)` yields the selected notes; `From<Command> for Edit` wraps one command. `View::step()` is the grid in beats (`crates/ff-ui/src/piano_roll/view.rs`, steps of 1/16 to 1 beat, default 1/4).
- `crates/ff-ui/src/app.rs`: `roll_keys` (:854) takes a fresh snapshot per key and calls `apply_roll` (:1099), which executes the request and reports errors with `self.fail`. `self.message` is the status-line text.
- `crates/ff-ui/src/keys.rs` and `crates/ff-ui/src/keys/help.rs` hold the `?` rows (`ROLL_KEYS`). `Ctrl+U` and `G` are unbound globally and in the roll today; `G` is audio gain only while the timeline is focused. Bare `Q` quits, so it is not used for quantize.

Contracts to keep: every existing roll key; a key during a drag does nothing (`Editor::keyboard` returns early when `self.drag.is_some()`); the selection survives the edit because IDs do not change; `each_roll_key_in_one_frame_uses_the_previous_keys_result` (`crates/ff-ui/tests/piano_roll_keys.rs:154`).

Files: `crates/ff-ui/src/piano_roll.rs`, `crates/ff-ui/src/piano_roll/input.rs`, `crates/ff-ui/src/keys/help.rs`, `crates/ff-ui/src/app.rs` only for the status message, `crates/ff-ui/tests/piano_roll_timing.rs` (new), `README.md`. No new packages.

### Dependents (from the impact map)

- `App::roll_keys` and `App::apply_roll` (`crates/ff-ui/src/app.rs:854,1099–1111`) are the only callers of `Roll::key`; `Roll::committed` selects `reply["note"]` when present, which these commands never return.
- The window prompt shares the registry parser, so `note quantize` and `note swing` typed after `:` already work once e08s01 and e08s02 land; this story adds keys only.
- Untested today and mattering here: no test presses a Ctrl combination other than Ctrl+A in the roll. Cover that Ctrl+U does not also trigger a global key.

## 5. Requirements

#### ADDED: Ctrl+U quantizes the selection

With the roll focused and at least one note selected, Ctrl+U sends one `Command::NoteQuantize` with the selected IDs in `note list` order, `grid` = `View::step()` and amount 100. The status line then reads `Quantized 3 notes to 1/4 beat.` (grid named as the roll names it). With nothing selected it sends nothing and the status line reads `Select notes first (Ctrl+A selects the clip).`

#### ADDED: G and Shift+G set swing on the selection

Each editor keeps a swing amount, 0 at first. G adds 10 (up to 100), Shift+G subtracts 10 (down to 0); then the roll sends one `Command::NoteSwing` with the selection, the roll's grid and the new amount, and the status line reads `Swing 30% on 1/4 beat.` At the limit the key still sends the command at that amount. With nothing selected the amount does not change and the same "Select notes first" message shows. Changing the grid or the selection does not reset the amount.

#### ADDED: Help and README

Add rows `Ctrl+U  Quantize selection to grid` and `G / Shift+G  More / less swing on selection` to the roll section of `?` and to the README's roll key table, with one sentence that swing snaps to the grid first.

## 17. Acceptance

`crates/ff-ui/tests/piano_roll_timing.rs`, driving the roll as `crates/ff-ui/tests/piano_roll_keys.rs` does:

- two off-grid notes selected with Ctrl+A, then Ctrl+U: both starts are on the roll grid, one undo step was added, one Ctrl+Z restores both, and the selection still holds both IDs;
- after `]` changes the grid, Ctrl+U uses the new step;
- G three times on eight sixteenths at the 1/4-beat grid gives the odd steps a 24-tick delay (30% of 80), took three undo steps, and Shift+G three times returns the straight grid;
- with nothing selected, Ctrl+U and G add no undo step and set the message;
- Ctrl+U and G during a drag do nothing; Ctrl+U does not undo, save or toggle anything else;
- a note at the end of a repeated clip's first pass stays inside it after Ctrl+U (the core rule, seen through the window).

`keys_fit_side_by_side_and_scroll_when_the_window_shrinks` and `shortcuts_name_registry_commands` in `crates/ff-ui/tests/shell.rs` still pass with the two new rows in `ROLL_KEYS` (`crates/ff-ui/src/keys/help.rs:19`). The roll itself looks the same, so no scene changes.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --locked --test piano_roll_timing --test piano_roll_keys --test piano_roll_mouse --test shell
```
