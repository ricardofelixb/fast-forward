# e03 — Clips and timeline: shared design

This extends `specs/epics/e01-fast-forward-v1/architecture.md`. Everything there still holds: five crates
(`ff-core ← ff-dsp ← ff-engine ← ff-ui ← ff-cli`), every change through `Document::execute`, one registry, undo
by whole-project snapshot with `Arc` tracks, ticks inside and beats outside, one `Mixer` for offline and live.
The reasons for each choice below are in `scope.yaml` under `decisions`.

## 1. Model

```rust
pub struct Track { id, name, volume_db, muted, patch, clips: Vec<Clip> }   // was: notes: Vec<Note>
pub struct Clip  { id: String, start: Ticks, length: Ticks, loops: u32, notes: Vec<Note> }
pub struct Note  { id, pitch, start, length, vel }                         // unchanged
```

- One time axis. `Clip::start` and `Note::start` are song beats. A clip's *window* is
  `start .. start + length`. Its *span* is `start .. start + length × loops`, and `Clip::end()` is the end of the
  span. `loops` arrives in e03s04; until then it is 1 everywhere.
- Invariants, checked on load and kept by every command:
  - `start ≥ 0`, `length > 0`, `1 ≤ loops ≤ 1000`;
  - every note starts inside its clip's window (it may ring past the end, see §4);
  - the spans of one track's clips do not overlap (touching is fine);
  - clips are ordered by start, notes inside a clip by start, pitch, then ID (the v1 note order).
- IDs: `c1`, `c2`, … from a new `next_id.clip` counter, never reused, unique in the project like note IDs.
- A bar is four beats (`Ticks::BAR`, 3 840 ticks). Bar lines are at multiples of four song beats.
- Read access for code that is not on the audio thread: `Track::clips() -> &[Clip]`, `Clip::{id, start, length,
  loops, end, notes}`, and `Track::notes() -> Vec<&Note>`, the track's stored notes across its clips in song
  order. `Track::notes()` allocates; it exists so queries, the window and tests read a track as in v1.
- `Project::clip(id) -> Result<(&Track, &Clip), CommandError>` finds a clip, with the `unknown_clip` error
  (`clip "c9" does not exist. Clips: c1 (t1, beats 0 to 4), c2 (t1, beats 8 to 12).`, hint
  `Use ff clip list to find clip IDs.`).

## 2. Placement: where a note added by track goes

`note add <track> <pitch> <start> <length>` and every MIDI take use this one rule. With `s` the note's start and
`e = s + length`, on the named track:

1. **Inside a clip.** If a clip's span contains `s`, the note goes into that clip. When `s` is in a repeat, the
   note is stored at the same place in the first pass (`s − length × pass`).
2. **Just after a clip.** Otherwise, if the last clip that ends at or before `s` is not looped and ends less than
   one bar before `s`, the note goes into that clip.
3. **A new clip.** Otherwise a clip is created. It starts at the bar line at or before `s`, or at the end of the
   clip before it if that is later. It ends at the bar line at or after `e`, or at the start of the next clip if
   that is earlier.

**Growing.** In cases 1 and 2, when the clip is not looped and `e` (or, in case 2, `s`) is past its end, the
clip's length grows to the bar line at or after `e`, or to the start of the next clip if that is earlier. A
looped clip never grows. A note that still reaches past its clip is stored whole and cut on playback (§4).

`note set` uses the growing rule too: a note stays in its clip. A new start before the clip's start, or at or
after the end the clip can grow to, fails with `outside_clip`.

`note list <track>`, `note clear <track>` and `note remove` work on stored notes across the track's clips. A
repeat is not a stored note, so `note list t1 --from 4 --to 8` over the second pass of a clip lists nothing.

## 3. File format version 2

```json
{
  "format": "fast-forward",
  "format_version": 2,
  "name": "song", "tempo": 120, "loop": {"on": false, "start": 0, "end": 16},
  "tracks": [
    {"id": "t1", "name": "lead", "volume_db": 0.0, "muted": false, "patch": "…",
     "clips": [
       {"id": "c1", "start": 0, "length": 4, "loops": 2,
        "notes": [{"id": "n1", "pitch": 60, "start": 0, "length": 1, "vel": 100}]}
     ]}
  ],
  "patches": [],
  "next_id": {"track": 2, "note": 2, "clip": 2}
}
```

- `ff state --json` is this document plus `revision`, as in v1.
- `loops` is written from e03s04 on and read as 1 when absent.
- Loading dispatches on `format_version`: 2 is read as is, 1 is converted and then read as 2, anything else fails
  with `unsupported project format version N; expected 1 or 2`.
- Conversion of version 1, on the JSON before it becomes a `Project`: for each track in order, a `notes` array
  that is not empty becomes one clip, numbered `c1`, `c2`, … in track order. The clip starts at the bar line at
  or before the earliest note start and ends at the bar line at or after the latest note end. An empty `notes`
  array becomes an empty `clips` array. `next_id.clip` is one more than the number of clips made. Then the
  version 2 checks run, so a v1 file with bad note data fails as it did before.
- Saving always writes version 2. Opening a v1 file does not mark the project dirty and writes nothing.

## 4. Playback

A track's *sounding notes* are its stored notes repeated once per pass:

```
for clip in clips (by start):  for pass in 0..loops:  for note in clip.notes (by start):
    start = note.start + clip.length × pass
    end   = min(note.start + note.length, clip.start + clip.length) + clip.length × pass
```

Because clips do not overlap and every note starts inside its window, this order is also the order of `start`.

- `ff-core` owns the walk, so both schedulers read the same thing:
  - `Sounding<'a> { note: &'a Note, pass: u32, start: Ticks, end: Ticks }`;
  - `Cursor`, three counters (clip, pass, note), `Copy`, no heap;
  - `Track::sounding(Cursor) -> Option<Sounding<'_>>`, `Track::after(Cursor) -> Cursor`,
    `Track::seek(impl Fn(Ticks) -> bool) -> Cursor` (the first sounding note whose start fails the test, as
    `partition_point` does), and `Track::sounding_note(id, pass) -> Option<Sounding<'_>>`.
  - Reason for depth: one definition of order, repeat and cut, so offline and live cannot drift apart, and the
    audio thread gets it without allocating.
- Offline (`crates/ff-dsp/src/lib.rs`, `TrackMixer::new`) builds its event list by walking from the first cursor.
- Live (`crates/ff-dsp/src/mixer.rs`, `LiveSchedule`) keeps a `Cursor` where it kept an index, and still holds
  the document's own `Arc<Track>`.
- A voice is known by note ID **and pass**: `NoteOn` gains `pass: u32`. When an edit arrives while playing, a
  sounding voice looks up its `(id, pass)`: if that sounding note still exists and has already started, the voice
  keeps going with the new end; otherwise it is released. This is the v1 rule, now per pass.
- A keyboard preview adopted when a take is committed takes the latest pass of its note that has already started
  at the playhead (e03s05).
- The default end of `ff render` and `ff measure` is the latest `end` over all sounding notes.

## 5. Commands

All are in `crates/ff-core/src/registry.rs`. Edits are one undo step each and work in `ff batch`.

| Command | Kind | Story | Reply or effect |
| --- | --- | --- | --- |
| `clip add <track> <start> <length>` | edit | e03s02 | `{"clip": "c1"}`; fails with `clip_overlap` |
| `clip list [track]` | query | e03s02 | `{"clips": [{"id", "track", "start", "length", "end", "notes"}]}` |
| `clip remove <clip>...` | edit | e03s02 | removes the clips and their notes, all or none |
| `clip move <clip> <start> [--track T]` | edit | e03s03 | shifts the clip and its notes; note IDs stay |
| `clip copy <clip> <start> [--track T]` | edit | e03s03 | `{"clip": "c2"}`; new clip and note IDs |
| `clip length <clip> <length>` | edit | e03s03 | fails with `clip_too_short` if a note would be left out |
| `clip loop <clip> <count>` | edit | e03s04 | sets `loops`, 1 to 1000; `clip list` gains `loops` |

- New parameter type `ParamType::ClipId` (`c` and digits), shown as `"type": "clip_id"` in `ff commands --json`.
- New outcome `Outcome::Clip { clip }`, printed as `Added clip c1.`
- `clip_overlap`: `clip c3 would overlap c2 (beats 16 to 24) on t1.`, hint
  `Move or remove c2, or choose another start.` Every command that places or stretches a clip checks it.
- `track list` rows gain `"clips"` (a count) beside `"notes"`; `ff state` text shows both counts.

## 6. Window

```
┌ transport ──────────────────────────────────────────────────────────┐
│ tracks (36 chars)   │ timeline: ruler, then one lane per track      │ patch
│ > t1 lead  [..]     │ ▏c1 ×3  ▕┆      ┆      ▏c2      ▕             │ panel
│   t2 bass  [..]     │          ▏c3      ▕                           │ (I)
├─────────────────────┴───────────────────────────────────────────────┤
│ piano roll of the chosen clip                                       │
├ status / prompt ────────────────────────────────────────────────────┤
```

- The arrangement (track list and timeline) is the upper part, a ruler row plus eight lanes high; more tracks
  scroll, list and lanes together. A lane is as tall as a track row and on the same line. The piano roll fills
  the rest. The patch panel stays on the right.
- Focus goes Tracks → Timeline → Roll → Patch (when shown) with Tab. The focused pane has the accent outline.
- The timeline has a *bar cursor*: the selected (armed) track and a bar. The *chosen clip* is the clip on that
  track whose span contains the cursor's beat, if any. Nothing else is selected or stored.
- Keys when the timeline is focused (e03s07 for moving and viewing, e03s08 for editing):

| Key | Does | Command |
| --- | --- | --- |
| Left / Right | Move the cursor one bar | — |
| Up / Down, K / J | Previous / next track (as everywhere) | `track arm` |
| Ctrl+= / Ctrl+- | Zoom time | — |
| P | Seek to the cursor | `seek` |
| Enter | On an empty bar: add a one-bar clip. On a clip: focus the piano roll | `clip add` |
| Shift+Left / Right | Move the clip one bar | `clip move` |
| Shift+Up / Down | Move the clip to the track above / below | `clip move --track` |
| D | Duplicate: copy the clip to just after itself | `clip copy` |
| Alt+Left / Right | Shorten / lengthen by a bar | `clip length` |
| , / . | One loop fewer / more | `clip loop` |
| Delete / Backspace | Remove the clip | `clip remove` |
| Shift+L | Set the song loop to the clip's span | `loop set` |

- Mouse (e03s07 click, e03s09 the rest): click places the cursor and selects the track; double-click on empty
  lane adds a one-bar clip, on a clip focuses the piano roll; dragging a clip moves it, also across lanes;
  dragging its right edge changes its length; right-click removes a clip. Drags snap to bars, to beats with
  Alt, send one command on release and none on Esc or onto another clip.
- A block shows the clip's ID and loop count, not its notes: a lane is one text row high.
- The piano roll (e03s10) shows the chosen clip's notes and dims the beats outside its window. Its cursor stays
  in the range that §2 assigns to that clip: the window of a looped clip; for other clips up to one bar past
  the end, or to the next clip. With no chosen clip the range is the timeline cursor's bar. The roll keeps
  sending the v1 note commands, so the clip is never named in a note edit.
- Modules: `crates/ff-ui/src/timeline.rs` with `timeline/{view.rs, paint.rs, input.rs}`, the piano roll's shape.

## 7. Deferred

Overlapping clips, linked copies, partial loops, split and join, clip names and colors, multi-clip selection,
note copy and paste, ghost notes of repeats in the piano roll, note marks inside timeline blocks, copy by
dragging, a view that follows the playhead, other time signatures. Reasons are in `scope.yaml`.
