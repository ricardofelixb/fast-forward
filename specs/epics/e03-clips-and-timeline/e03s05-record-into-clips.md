# e03s05 — MIDI takes land in clips

## 1. Story

As a keyboard player, I arm a track, press record and play. What I played ends up in the clip I played over, or
in a new clip where there was none, and playing over a looped clip adds my notes to every pass, so that recording
works in an arranged song without me choosing a clip first.

## 2. Type, risk, context

- Type: change to recording. Risk: P1. BCPs: 3.
- Depends on: e03s04.
- Shared reference: `specs/epics/e03-clips-and-timeline/architecture.md` §2, §4.

Accepted limits: a take is placed note by note with the placement rule, so a silence of a bar or more inside a
take on empty timeline gives two clips; a take never creates overlapping clips and never moves a clip; a note
held past the end of a looped clip is stored whole and heard cut; there is no "record into a new clip on top"
mode.

## 3. Context

A take becomes `note add` commands on the armed track (`crates/ff-engine/src/recorder.rs:13–35`), run as one
batch per take or per song-loop pass (`Pass::commit`). Since e03s01 `note add` places notes into clips, and
since e03s04 into repeats, so a take already lands in clips. What is left is the sound at the moment a take is
published: keyboard notes that are still sounding (previews) are handed over to the project's new notes by note
ID (`crates/ff-engine/src/live.rs:239–251`, `Mixer::adopt_previews`, `Voice::adopt`), and a voice is now known by
note ID and pass. Without the pass, a preview adopted inside a repeat is judged against the first pass and cut.

Purpose of the adoption path and who calls it: let a recorded note keep sounding, once, when its take becomes
project notes. Called from `LiveEngine::apply_edit` on the audio thread when an edit arrives with a `Commit`.
Contract: no retrigger, no cut, no allocation; note IDs of a pass are consecutive from `next_note_number()`.

Files touched: `crates/ff-dsp/src/{voice.rs, graph.rs, mixer.rs}`, `crates/ff-engine/src/live.rs`, new
`crates/ff-engine/tests/record_clips.rs`, `README.md` (the recording section).

No new external packages.

### Dependents (from the impact map)

- Capture and commit: `crates/ff-engine/src/live.rs:291–305, 330–365, 400–418, 239–280, 447–466`,
  `crates/ff-engine/src/recorder.rs:13–35, 89–172, 219–270`, `crates/ff-engine/src/session.rs:135–140, 364–402`.
  Tests: `crates/ff-engine/tests/midi_record.rs:69, 100, 123, 156, 177, 219, 232`,
  `crates/ff-engine/tests/midi_device.rs:57–58` (ignored, needs ALSA).
- `crates/ff-engine/tests/realtime.rs:22` records while edits arrive and must stay free of allocation.
- A batch of `note add` commands gives consecutive note IDs also when it creates clips, because clip IDs come
  from their own counter. The commit relies on that; a test pins it.

## 5. Requirements

#### MODIFIED: Where a take lands (`ff-engine`, by way of `ff-core`)

**Before:** a take's notes are added to the armed track's one list.

**After:** each note is placed by architecture.md §2. A take, or one song-loop pass of it, is still one undo
step, and that step also takes back any clip the take created and any growth of a clip.

#### MODIFIED: Handing a sounding preview to its note (`ff-dsp`, `ff-engine`)

**Before:** an adopted preview takes the note's ID.

**After:** it takes the note's ID and the latest pass of that note that has started at the playhead (pass 0 in a
clip that is not looped). Its end is that pass's sounding end, so a note that rings past its clip stops at the
end of the pass.

#### MODIFIED: Documents

**Before:** the README says a take is added to the armed track.

**After:** it says in two sentences where a take's notes go, and that playing over a looped clip adds to every
pass.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-engine/tests/record_clips.rs` (new), in the style of `tests/midi_record.rs`:

- On an empty track, keys played at beats 1 and 2.5 give one clip from 0 to 4 with two notes. One `undo` removes
  the notes and the clip.
- Over a clip from 0 to 8, a take adds its notes to that clip; no clip is created and its length stays 8.
- A take that starts inside a clip from 0 to 4 and plays on to beat 5.5, with nothing after the clip, grows the
  clip to 8 and all notes are in it.
- Keys at beat 1 and beat 13 on an empty track give two clips, 0 to 4 and 12 to 16, in one undo step.
- With a clip from 0 to 4 looped four times, a key at beat 9 is stored at beat 1 of that clip; with playback
  going on, the note sounds again in the fourth pass.
- With the song loop on over beats 8 to 12 (the third pass of that clip), a downbeat note recorded in one cycle
  is heard once in the next cycle: publishing the pass neither cuts it nor plays it twice (the checks of
  `publishing_the_pass_does_not_cut_or_double_play_previews`).
- The notes of a take that created two clips have consecutive IDs starting at the project's next note number.
- Every test in `tests/midi_record.rs` passes with changes only where it reads the model's shape, and
  `tests/realtime.rs` passes.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo test -p ff-engine --locked --test record_clips --test midi_record --test realtime
```
