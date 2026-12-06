# e08s01: Quantize note starts with a command

## 1. Story

As someone tightening a part, I can run `ff note quantize n1 n2 --grid 0.25` and have those notes start on the nearest sixteenth, or part of the way there with `--amount 50`, so an agent and the window can fix timing with one command.

## 2. Type, risk, context

Feature, P1, 5 BCPs. No dependencies. First of three command stories that touch the same files; runs beside e08s06.

Accepted limits: note starts only, never ends or lengths. No quantize while recording. The grid counts from song beat 0, not from the clip start. A note whose nearest line is outside its clip's editable range goes to the nearest line inside it instead of wrapping to the other end of a repeated clip. Notes are named by ID; there is no "whole clip" or time-range form.

## 3. Context and dependents

What Ableton Live does (Live 12 manual, [Editing MIDI, "Quantizing Notes"](https://www.ableton.com/en/live-manual/12/editing-midi/) and [MIDI Tools, "Quantize"](https://www.ableton.com/en/live-manual/12/midi-tools/#quantize)): select notes and choose Quantize (Ctrl+U). It "adjusts the timing of selected notes by moving or stretching them", to the current grid or a chosen meter value including triplets, on note start, end, or both. "Quantizing the note end will stretch the note." Amount "will move notes only by a percentage of the set quantization value", so a part can be tightened without sounding fully quantized. This is separate from grooves (e08s02).

| Live | Fast Forward | |
| --- | --- | --- |
| Acts on the selected notes | Acts on the note IDs given | match |
| Grid: current grid or a chosen value, triplets included | `--grid` in beats, any value of one tick or more (0.25 sixteenth, 1/3 beat is typed 0.333333 and rounds to 320 ticks) | match |
| Amount as a percentage | `--amount 0..100`, default 100 | match |
| Start, end, or both | starts only; length kept, so the end moves with the start | simpler |
| With no selection, transforms use the clip loop | at least one note ID required | simpler |
| Settings remembered between uses | every call states its grid | simpler |

Code this builds on:

- `crates/ff-core/src/registry.rs`: the `commands!` table defines `Command`, `SPECS` and `build`. `note remove <note...>` is the model for a `Rest` positional of `NoteId`s; flags can follow it. `Command::validate` and `Project::apply` (`crates/ff-core/src/model/document.rs:281`) are exhaustive matches, so the new variant needs an arm in each. `Kind::Edit`.
- `crates/ff-core/src/model/document.rs`: `set_note` (:865–905) keeps a note in its clip, rejects a start outside `[clip.start, end_to_fit(..))` with `outside_clip`, grows an unrepeated clip and re-sorts. `note_index` (:912) gives `unknown_note`. `remove_notes` (:933) rejects a repeated ID with `invalid_argument` "duplicate note ID". `Document::execute` stages on a clone and records one undo step.
- `crates/ff-core/src/model/clip.rs`: `window_end()` is the end of the first pass; `end_to_fit(note_end, next_start)` grows an unrepeated clip to the bar, capped at the next clip.
- `crates/ff-core/src/values.rs`: `Ticks(i64)`, 960 per beat, `TryFrom<f64>` rounds.
- `crates/ff-cli/src/output.rs:244–259` (`edited`) prints `Applied <command>.` for `Outcome::Changed`.

Contracts to keep: `note set` behaviour and messages; the registry test that every command has help and an example (`crates/ff-core/tests/registry.rs`); the commands snapshots in `crates/ff-cli/tests/snapshots/commands__commands_{json,text}.snap` change only by the added command.

Files: `crates/ff-core/src/registry.rs`, `crates/ff-core/src/model/document.rs`, a new `crates/ff-core/src/model/timing.rs` for the grid arithmetic, `crates/ff-core/tests/note_quantize.rs` (new), `crates/ff-cli/tests/notes.rs` (new), the two commands snapshots, `README.md`. No new packages.

### Dependents (from the impact map)

- Callers of note edits: the CLI (`crates/ff-cli/src/route.rs:85–95,199–228`), live IPC (`crates/ff-engine/src/ipc.rs:221`, `crates/ff-engine/src/session.rs:310–333`), `ff batch`, and the window prompt, all through the registry. Nothing else needs a change for a new edit command.
- `crates/ff-ui/src/piano_roll.rs` prunes its selection when the track snapshot changes; quantize keeps IDs, so the selection survives.
- Untested today and mattering here: there is no test that names the editable range of a note (first pass, or up to the next clip). This story's tests are the first; e08s02 and e08s03 reuse the helper.

## 5. Requirements

#### ADDED: `note quantize <note...> --grid <beats> [--amount <percent>]`

Help: "Move note starts to the nearest grid line". Example: `ff note quantize n1 n2 --grid 0.25`. `--grid` is required, in beats, and must be at least one tick after rounding; `--amount` is 0 to 100, default 100.

For each note, with `G` the grid in ticks and `s` its start:

1. Range: the note's clip gives `[lo, hi)`. `lo` is the clip start. For a repeated clip `hi` is the end of the first pass. For an unrepeated clip `hi` is the next clip's start on that track, or unbounded when it is the last clip.
2. Target: the multiple of `G` (counted from song beat 0) nearest to `s`; a note exactly half way goes to the later line. If that line is outside the range, use the nearest multiple of `G` inside it. If the range holds no multiple of `G`, the note does not move.
3. New start: `s + round((target - s) * amount / 100)`, rounded to the nearest tick with halves away from zero. Because `target` is inside the range and the move is toward it, the result is inside the range.
4. Pitch, length, velocity and ID do not change. An unrepeated clip grows exactly as `note set --start` grows it; a repeated clip does not change. Notes are re-sorted.

Notes may belong to different clips and tracks; each uses its own clip's range. Put steps 1 and 2 in one function in `timing.rs` that takes the grid, the start and the range, so e08s02 can reuse it.

#### ADDED: Errors, undo and output

An unknown ID fails with the existing `unknown_note` error; an ID given twice fails as in `note remove`; a grid that rounds below one tick or an amount outside 0–100 fails as an argument error before anything is applied. On any failure the project, the undo history and the dirty flag are unchanged. A successful call is one undo step whatever the number of notes, including when no note needed to move. The result is `Outcome::Changed`, so text output is `Applied note quantize.` and `--json` matches other edits.

#### ADDED: Documentation

`README.md` gains a short "Timing" part in the notes section with one quantize example and the range rule in one sentence, and stops saying nothing can quantize (keep "Recording ... does not quantize"). `ff commands --json` and `ff note --help` list the command from the registry with no hand-written help.

## 17. Acceptance

`crates/ff-core/tests/note_quantize.rs` proves, with exact ticks:

- starts at 0.1, 0.13, 0.37 and 0.9 beats with `--grid 0.25` land on 0, 0.25, 0.25 and 1; lengths, pitches, velocities and IDs are unchanged and `note list` order follows the new starts;
- a start exactly between two lines goes to the later one;
- `--amount 50` moves 0.1 to 0.05 and `--amount 0` moves nothing; a triplet grid (`--grid 0.333333`) uses 320 ticks;
- in a four-beat clip repeated three times, a note at 3.95 with `--grid 0.25` lands on 3.75, and the clip's start, length and repeats are unchanged;
- with `--grid 4`, a note at 7 in a clip from 4 to 8 followed by a clip at 8 lands on 4, not 8; a note in the last, unrepeated clip that quantizes past its end grows the clip as `note set` does;
- a repeated clip whose first pass holds no grid line (`clip add t1 1 2`, `clip loop c1 2`, `--grid 4`) leaves its notes where they are;
- one call over notes in two tracks is one undo step, and undo restores every start;
- an unknown ID, a repeated ID, `--grid 0` and `--amount 101` each fail and leave the project and the undo count unchanged; the same command as line 2 of a batch fails the whole batch with the line number.

`crates/ff-cli/tests/notes.rs` runs `ff -p` on a temp project: the text reply is `Applied note quantize.`, `note list --json` shows the moved start, and a failing call prints the existing error shape. The commands snapshots are re-accepted and their diff adds only `note quantize`.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-core --locked --test note_quantize --test registry --test commands
cargo test -p ff-cli --locked --test notes --test commands
```
