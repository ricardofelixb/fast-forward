# e08s03: Copy notes to another beat or clip with a command

## 1. Story

As someone repeating a phrase, I can run `ff note copy n1 n2 n3 --to 8` and get the same notes again starting at beat 8, or add `--clip c2` to put them in another clip, with new IDs I can go on editing.

## 2. Type, risk, context

Feature, P1, 5 BCPs. Runs after e08s02 because it edits the same files; it uses e08s01's range helper.

Accepted limits: the source notes must all be in one clip. The copies must fit the destination clip's editable range or the command is refused; nothing is folded into a repeat, no clip is created, and a repeated clip is never resized. Notes already at the destination are left alone, even at the same pitch and time. No cut and no duplicate command.

## 3. Context and dependents

What Ableton Live does (Live 12 manual, [Editing MIDI](https://www.ableton.com/en/live-manual/12/editing-midi/), "Editing MIDI Notes", "Selecting Notes and Timespan" and "Moving Notes"): editing is "selection-based: you select something ... then execute a command (e.g., Cut, Copy, Paste, Duplicate)". Clicking in the editor "selects a point in time, represented by a flashing insert marker", and "Notes in the clipboard will be pasted starting at the location of the insert marker." So a paste keeps each note's pitch and the spacing between notes, and puts the earliest one at the marker. Where a new note lands on an existing one, "if the new note overlaps with the beginning of the original note, the original note will be overwritten. If the new note overlaps with the end of the original, the original note will be shortened." Ctrl+drag copies by mouse.

| Live | Fast Forward | |
| --- | --- | --- |
| Copy, then Paste at the insert marker | one command: source IDs and `--to` | match in effect |
| Earliest note at the marker, spacing and pitch kept | same; length and velocity kept too | match |
| Paste into whichever clip is open | `--clip`, default the sources' own clip | match |
| Overlapped notes are overwritten or shortened | existing notes untouched | simpler |
| Paste can extend past the clip; the loop brace is separate | must fit the first pass of a repeated clip; an unrepeated clip grows up to the next clip | simpler |
| Cut, Duplicate, Ctrl+drag, Duplicate Time | none | deferred |

Code this builds on:

- `crates/ff-core/src/model/document.rs`: `copy_clip` (:698–729) is the model for fresh IDs: clone `next_id`, take IDs with `next_id(&mut counter, 'n')` (:1068), re-sort, commit the counter only on success. `add_note` (:803–863) grows an unrepeated clip with `end_to_fit` and folds a single note into a repeated clip's first pass; this command grows the same way but never folds. `Outcome` is `serde(untagged)`; `Outcome::Note { note }` is the single-ID form.
- `crates/ff-core/src/registry.rs`: `NOTE`, `CLIP` param consts, `Rest` positionals. A `Rest` positional takes every remaining bare word, so the destination beat is a required flag, `--to`, as `--grid` is for `note quantize`.
- `crates/ff-cli/src/output.rs:244–259` (`edited`) chooses the text line by which key the outcome has.

Contracts to keep: `Outcome::Note` and `Added note n1.`; `copy_clip`'s ID order; every existing `Outcome` consumer that matches on `"note"`, `"clip"`, `"applied"` or `"command"` keys (`crates/ff-cli/src/output.rs`, `crates/ff-ui/src/piano_roll.rs` `Roll::committed`, `crates/ff-ui/src/app.rs`) still reads its key. The new key is `"notes"`.

Files: `crates/ff-core/src/registry.rs`, `crates/ff-core/src/model/document.rs`, `crates/ff-core/src/model/timing.rs`, `crates/ff-core/tests/note_copy.rs` (new), `crates/ff-cli/src/output.rs`, `crates/ff-cli/tests/notes.rs`, the two commands snapshots, `README.md`. No new packages.

### Dependents (from the impact map)

- `clip copy` (`crates/ff-core/src/model/document.rs:698–735`, tested in `crates/ff-core/tests/clip_arrange.rs:194–255`) shares the note counter. A test here must show that a clip copy after a note copy, and the reverse, never reuse an ID.
- Live clients (`crates/ff-cli/tests/live_session.rs:421,523`) read outcomes over IPC as JSON; the new variant must serialize to `{"notes":[...]}` and not be mistaken for another untagged variant.
- e08s05 reads `reply["notes"]` to select what was pasted.
- Untested today and mattering here: undo after an edit that allocated IDs does not hand the same IDs out twice in a way that breaks redo. Cover copy, undo, redo, copy.

## 5. Requirements

#### ADDED: `note copy`

`note copy <note...> --to <beats> [--clip <clip>]`. Help: "Copy notes so the earliest starts at a beat". Example: `ff note copy n1 n2 n3 --to 8`. `--to` is required.

1. Sources: every ID must exist, none twice, and all in one clip; otherwise fail (`unknown_note`, the duplicate error, or an argument error "notes are in different clips" with the hint "Copy from one clip at a time.").
2. Destination: `--clip` or the sources' clip. It must be a note clip; an audio clip or unknown clip fails with the existing errors for those.
3. Placement: `offset = to - earliest source start`. Each copy starts at its source's start plus `offset`, with the source's pitch, length and velocity.
4. Range: every copy's start must lie in the destination's editable range from e08s01 (`[clip start, end of first pass)` when repeated; `[clip start, next clip start)` or unbounded when unrepeated). If any does not, fail with an error that names the clip and its range in beats, in the style of `outside_clip`, with the hint "Paste inside the clip." An unrepeated destination grows to fit the latest copy's end exactly as `note add` grows it. A repeated destination is not changed.
5. IDs: copies take new IDs from the note counter in source order (start, then pitch, then ID). The counter advances only if the command succeeds.
6. Sources are unchanged. Copying onto the sources' own position is allowed and makes doubles.

#### ADDED: Result, undo and output

Add `Outcome::Notes { notes: Vec<String> }` listing the new IDs in the order they were made. Text output: `Copied 3 notes: n7 n8 n9.` (`Copied 1 note: n7.` for one). `--json` carries `notes`. One call is one undo step; undo removes every copy and restores any clip growth; redo brings back the same IDs. A failed call changes nothing, including the counter.

#### ADDED: Documentation

README notes section: one example and two sentences (earliest note lands on the start; must fit the clip's first pass when it repeats).

## 17. Acceptance

`crates/ff-core/tests/note_copy.rs` proves:

- three notes at 0, 0.5 and 1.25 copied to 8 in a clip that covers it start at 8, 8.5 and 9.25 with the same pitches, lengths and velocities, IDs one above the previous highest in source order, and the sources unchanged;
- `--clip` on another note track's clip puts the copies there; the same call into an audio clip fails;
- sources in two clips fail; an unknown or repeated ID fails; each failure leaves the project, the note counter (shown by the next `note add` ID) and the undo count unchanged;
- into a four-beat clip repeated three times: a paste whose last copy starts at 3.5 succeeds and the clip is unchanged; one whose last copy starts at 4 fails and adds nothing; a start before the clip fails;
- into an unrepeated clip followed by another clip: a copy that would start at or after the next clip fails; one that fits grows the clip as `note add` would;
- copy, undo, redo, copy: no ID is ever used twice, and a `clip copy` in between gets distinct note IDs;
- inside a batch, a failing `note copy` on a later line leaves the earlier lines unapplied.

`crates/ff-cli/tests/notes.rs` checks the text line for one and for several copies and the JSON `notes` array, on disk and through a live `ff serve --no-audio --no-midi` session. The commands snapshots add only `note copy`.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-core --locked --test note_copy --test registry --test commands --test undo --test clip_arrange
cargo test -p ff-cli --locked --test notes --test commands --test live_session
```
