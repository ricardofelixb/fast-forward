# e08s02: Swing notes with a command

## 1. Story

As someone who wants a straight part to shuffle, I can run `ff note swing n1 n2 n3 --grid 0.25 --amount 60` and hear every second sixteenth play late, and run it again with another amount without the delay piling up.

## 2. Type, risk, context

Feature, P1, 3 BCPs. Depends on e08s01 for the range and nearest-line function and the test fixture. Runs beside e08s07.

Accepted limits: swing is written into the notes; there is no per-clip groove that plays back live, no groove files, no random timing and no groove velocity. Swing always snaps the notes to its grid first, so loose timing is not kept. The most swing is a triplet feel. On-beat and off-beat steps count from song beat 0.

## 3. Context and dependents

What Ableton Live does (Live 12 manual, [Using Grooves](https://www.ableton.com/en/live-manual/12/using-grooves/), "Adjusting Groove Parameters" and "Committing Grooves"): a groove is a file assigned to a whole clip, and it plays back live. Its Base is "the timing resolution against which the notes in the groove will be measured". Quantize is "the amount of straight quantization that is applied before the groove is applied". Timing is "how much the groove pattern will affect any clips which are using it". Random adds timing fluctuation, Velocity applies the groove's dynamics, and Global Amount scales them all. Commit "writes your groove parameters to the clip. For MIDI clips, this moves the notes accordingly." Groove and quantize are different operations in Live: the Quantize tool pulls notes onto a grid, a groove pushes them toward a pattern that is deliberately off it.

| Live | Fast Forward | |
| --- | --- | --- |
| Groove assigned to a clip, heard live, written by Commit | one command that moves the notes now, like Commit | simpler |
| Applies to every note in the clip | applies to the note IDs given | simpler (and finer) |
| Base chooses the resolution | `--grid` in beats | match |
| Quantize 0–100% before the groove | always 100% | simpler |
| Timing 0–100% of the groove's pattern | `--amount 0..100` of a triplet swing pattern | match for one built-in pattern |
| Pattern comes from a groove file | fixed: every second grid step late | simpler |
| Random, Velocity, Global Amount | none | deferred |
| Quantize is a separate tool | `note quantize` is a separate command | match |

Code this builds on: e08s01's `crates/ff-core/src/model/timing.rs`, the `note quantize` arms in `crates/ff-core/src/registry.rs` and `crates/ff-core/src/model/document.rs`, and `crates/ff-core/tests/note_quantize.rs` for the fixture. Contracts to keep: `note quantize` results are unchanged by this story.

Files: `crates/ff-core/src/registry.rs`, `crates/ff-core/src/model/document.rs`, `crates/ff-core/src/model/timing.rs`, `crates/ff-core/tests/note_swing.rs` (new), `crates/ff-cli/tests/notes.rs`, the two commands snapshots, `README.md`. No new packages.

### Dependents (from the impact map)

- Same callers as e08s01: CLI, live IPC, batch and the window prompt reach it through the registry with no further change.
- e08s04 sends this command from the roll and relies on a repeat with a new amount replacing the old swing.

## 5. Requirements

#### ADDED: `note swing <note...> --grid <beats> --amount <percent>`

Help: "Delay every second grid step for a swing feel". Example: `ff note swing n1 n2 n3 --grid 0.25 --amount 60`. Both flags are required; `--grid` follows the `note quantize` rule; `--amount` is 0 to 100 (0 is straight, 100 is a triplet feel).

For each note, with `G` the grid in ticks, `[lo, hi)` its range as in e08s01, and `d = round(G / 3 * amount / 100)` ticks (halves up):

1. A slot is a multiple `k * G` of the grid counted from song beat 0. Its position is `k * G` when `k` is even and `k * G + d` when `k` is odd.
2. Choose the slot whose grid line `k * G` is nearest to the note's start, ties to the later line. If that slot's position is outside the range, choose the nearest slot (by grid line) whose position is inside it. If no slot fits, the note does not move.
3. The new start is the slot's position. Pitch, length, velocity and ID are unchanged; clip growth and sorting are as in `note quantize`.

Because `d` is at most a third of a step, a swung note's nearest grid line is still its own slot. So the same command twice changes nothing the second time, a new amount replaces the old delay instead of adding to it, and `--amount 0` gives the same starts as `note quantize` at 100%.

#### ADDED: Errors, undo, output and documentation

Same as `note quantize`: unknown or repeated IDs and bad arguments fail with nothing applied; one undo step per call; `Outcome::Changed`, printed as `Applied note swing.`. The README timing part gains one swing example and one sentence saying swing replaces, not stacks.

## 17. Acceptance

`crates/ff-core/tests/note_swing.rs` proves, with exact ticks:

- eight sixteenths at 0, 0.25 … 1.75 with `--grid 0.25 --amount 100` start at ticks 0, 320, 480, 800, 960, 1280, 1440, 1760; lengths and velocities are unchanged;
- the same call again leaves every start unchanged; `--amount 50` afterwards gives odd steps a delay of 40 ticks, not 120; `--amount 0` afterwards returns the straight grid;
- loosely played starts (0.02, 0.27, 0.49 beats) land on their slots (0, 240 + d, 480);
- `--amount 0` equals `note quantize` at 100% on the same fixture;
- in a repeated clip whose first pass ends off the grid, a note whose odd slot would land past the first pass takes the nearest slot inside it, and the clip is unchanged;
- one undo restores all starts; an unknown ID or `--amount 101` fails with the project and undo count unchanged.

`crates/ff-cli/tests/notes.rs` gains the `Applied note swing.` reply; the commands snapshots add only `note swing`.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-core --locked --test note_swing --test note_quantize --test registry --test commands
cargo test -p ff-cli --locked --test notes --test commands
```
