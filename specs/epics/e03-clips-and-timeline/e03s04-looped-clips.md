# e03s04 — Looped clips, the same offline and live

## 1. Story

As an agent, I run `ff clip loop c1 4` and a one-bar drum pattern plays for four bars, in `ff render` and in the
running session alike, so that a repeated part is one clip and one number. As a person listening while an agent
edits, I never hear a click or a stuck note when a loop count changes.

## 2. Type, risk, context

- Type: feature on the audio path. Risk: P0. BCPs: 8.
- Depends on: e03s03.
- Shared reference: `specs/epics/e03-clips-and-timeline/architecture.md` §1 to §5.

Accepted limits: a loop count is a whole number from 1 to 1000, so a part cannot stop partway through a pass;
every pass sounds the same; a repeat is not a stored note, so `note list --from --to` over a repeat lists nothing
and a repeat cannot be edited on its own; a looped clip does not grow when a note is added, the note is cut at
the end of the pass; until e03s05 a note recorded from the keyboard into a repeat may be cut short at the moment
the take is committed.

## 3. Context

After e03s03 every clip plays once and `pass` is always 0 in the walk (`crates/ff-core/src/model/walk.rs`). This
story adds the `loops` field, the command that sets it, the passes in the walk, and the pass in a voice's
identity. The impact map's main risk sits here: live playback finds a sounding voice by note ID
(`crates/ff-dsp/src/voice.rs:133–174`), and a looped clip plays one note ID at several places.

Purpose of the code it changes, and who calls it:

- The walk: the one order of a track's sounding notes. Called by the offline scheduler
  (`crates/ff-dsp/src/lib.rs`, `TrackMixer::new`), by the live scheduler (`crates/ff-dsp/src/mixer.rs`,
  `LiveSchedule`), and by voice reconciliation after an edit. Contract: no allocation, strictly ordered by start.
- `NoteOn` and `Voice` (`crates/ff-dsp/src/voice.rs`): one sounding voice. Contract: a voice started by the
  project is found again after an edit, or released.

Files touched: `crates/ff-core/src/{registry.rs, model/clip.rs, model/walk.rs, model/document.rs,
model/file.rs}`, `crates/ff-dsp/src/{lib.rs, mixer.rs, voice.rs, graph.rs}`, `crates/ff-engine/src/query.rs`,
`crates/ff-cli/src/output.rs`, `README.md`, `AGENTS.md`, CLI snapshots, tests named below.

No new external packages.

### Dependents (from the impact map)

- Offline WAV and measure: `crates/ff-dsp/src/lib.rs:42–77, 129–205`, `crates/ff-dsp/src/render.rs:70–107,
  131–165` (default end and quiet start come from the latest note end), `crates/ff-engine/src/query.rs:95–144`,
  `crates/ff-dsp/src/measure.rs:39–60`. Tests: `crates/ff-dsp/tests/render.rs:28, 48, 72, 95, 142, 174`,
  `crates/ff-cli/tests/measure.rs:37, 63, 94`, `crates/ff-cli/tests/notes_to_wav.rs:27–95`.
- Real-time: `crates/ff-dsp/src/mixer.rs:15–18, 66–71, 219–226, 263–310, 316–368, 399–404`,
  `crates/ff-dsp/src/graph.rs:254–258`, `crates/ff-dsp/src/voice.rs:37–49, 84–89, 133–174`,
  `crates/ff-engine/src/live.rs:143–156, 225–251, 324–337`, `crates/ff-engine/src/transport.rs:165–199` (song
  loop wrap and seek reposition the schedule). Tests: `crates/ff-engine/tests/transport.rs:19, 34, 70, 90, 101`,
  `crates/ff-engine/tests/live_edits.rs:56, 98`, `crates/ff-engine/tests/realtime.rs:22`.
- MIDI take commit names voices by note ID (`crates/ff-engine/src/live.rs:239–251`); tests
  `crates/ff-engine/tests/midi_record.rs:69, 100, 123, 156, 177, 219, 232` must keep passing. The pass rule for
  adopted previews is e03s05.
- File: `crates/ff-core/src/model/file.rs:108–163`; tests `crates/ff-core/tests/file.rs:10–65`.
- The offline scheduler does not expand the song loop (`loop on`); that stays so. Clip loops are part of the
  song and are expanded offline.

## 5. Requirements

#### ADDED: `loops` on a clip (`ff-core`)

- `Clip::loops()`, 1 to 1000, written to the file and to `ff state --json` for every clip and read as 1 when the
  field is absent. A value outside the range fails to load with `clip has an invalid start, length, or loop count`.
- `Clip::end()` is `start + length × loops`. Every overlap check of e03s01 to e03s03 (`clip add`, `clip move`,
  `clip copy`, `clip length`, loading) uses the span. `clip copy` keeps the loop count. `clip move` moves the
  whole span.

#### ADDED: `clip loop <clip> <count>` (edit)

- Sets how many times the clip plays. `count` is an integer parameter with `min` 1 and `max` 1000 in
  `ff commands --json`. Fails with `unknown_clip`, or with `clip_overlap` when the longer span would reach the
  next clip. Example: `ff clip loop c1 4`.

#### MODIFIED: Placement and note edits (`ff-core`)

**Before:** a note added by track lands in the clip whose window holds its start, an adjacent clip grows.

**After:** architecture.md §2 in full. A start inside a repeat is stored at the same place in the first pass
(`note add t1 C4 9 1` into a clip at 0 of length 4 looped four times stores beat 1). A looped clip never grows
and is never extended by case 2: a note after it starts a new clip. `note set` on a note of a looped clip must
keep the start inside the window, else `outside_clip`.

#### MODIFIED: The walk and both schedulers (`ff-core`, `ff-dsp`)

**Before:** one pass per clip; a voice is known by its note ID.

**After:** the walk yields every pass as in architecture.md §4, with `Sounding::pass`. `NoteOn` carries `pass`,
both schedulers set it, and a voice is looked up after an edit by note ID and pass. A voice whose pass no longer
exists (the count went down) is released; raising the count changes nothing that is sounding. The noise seed of a
voice still comes from the note ID alone, so every pass sounds the same.

#### MODIFIED: Listings

**Before:** `clip list` rows have `id, track, start, length, end, notes`.

**After:** rows also have `loops`, and `end` is the end of the span. The text row is
`c1  t1  0  4  x4  3 notes`.

#### MODIFIED: Documents

**Before:** README and AGENTS.md do not mention loops of clips.

**After:** the README table lists `clip loop`, with one line telling a clip's loop count from the song loop
(`loop on`); AGENTS.md says that a repeat is heard but is not a stored note.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-core/tests/clip_loops.rs` (new):

- `clip loop c1 4` on a clip from 0 to 4 gives `end` 16; `undo` gives 4. `clip loop c1 0` and `clip loop c1 1001`
  are refused by the parser with the range in the message.
- With another clip at beat 8, `clip loop c1 3` fails with `clip_overlap` and `clip loop c1 2` succeeds.
- The walk over a clip (0 to 4, looped 3, notes at 1 and 3.5 with length 1) yields six sounding notes with starts
  1, 3.5, 5, 7.5, 9, 11.5, passes 0, 0, 1, 1, 2, 2, and ends 2, 4, 6, 8, 10, 12. `seek` to beat 7 lands on the
  note at 7.5, and `sounding_note(id, 2)` gives the start 9.
- `note add t1 C4 9 1` stores a note at beat 1 in the looped clip and creates no clip. `note add t1 C4 13 1`
  after a looped clip that ends at 12 creates a new clip from 12 to 16. `note add t1 C4 3 4` into the looped clip
  leaves its length at 4.
- `clip copy` of a looped clip has the same loop count; `clip move` of a looped clip onto a place where only its
  first pass would fit fails with `clip_overlap`.
- A file without `loops` loads with 1; a saved file has `"loops"` on every clip; `"loops": 0` fails to load.

Checked by tests in `crates/ff-dsp/tests/clips.rs`:

- At 120 BPM with the default patch, a clip of four beats with one short note, looped three times, renders three
  stretches of 96 000 frames with equal samples, and the render is exactly two passes (192 000 frames) longer
  than the render of the same clip unlooped.
- The same clip unlooped renders the same samples as the first stretch.
- A note that rings past the end of its clip is cut in every pass (each stretch equals the first).
- A looped clip on a muted track is silent in the mix and sounds in `--track` renders, as before.

Checked by tests in `crates/ff-engine/tests/clip_loops.rs` (new) and `tests/realtime.rs`:

- Playing from zero, a project with two tracks, a looped clip on each and an unlooped clip after one of them
  gives bit-for-bit the offline render, processed in blocks of 514 frames (the pattern of
  `playback_from_zero_matches_offline_render`).
- After a seek to the start of the third pass, the live output equals the first stretch of the offline render.
- With the song loop on over two passes of a four-pass clip, each cycle after the first has the same samples.
- While the third pass is sounding, `clip loop c1 2` releases the voice (the output decays); `clip loop c1 8`
  while playing changes nothing until the fifth pass, which then plays.
- The counting allocator test plays a looped clip across song-loop wraps while `clip loop`, `clip move` and
  `note add` into a repeat arrive: no allocation and no free in the callback.

Checked through the CLI:

- `ff clip loop c1 4` then `ff clip list --json` shows `loops` 4 and `end` 16; `ff measure --json` reports a
  longer duration than before the loop; the command and help snapshots are updated and reviewed.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
tmp=$(mktemp -d)
"$ff" commands --json | jq -e '.commands[] | select(.name == "clip loop") | .params[] | select(.name == "count") | .min == 1 and .max == 1000'
"$ff" project new "$tmp/song.ffp"
"$ff" -p "$tmp/song.ffp" track add drums
"$ff" -p "$tmp/song.ffp" clip add t1 0 4
"$ff" -p "$tmp/song.ffp" note add t1 C2 1 0.5
"$ff" -p "$tmp/song.ffp" render "$tmp/once.wav"
"$ff" -p "$tmp/song.ffp" clip loop c1 4
"$ff" -p "$tmp/song.ffp" clip list --json | jq -e '.clips[0].loops == 4 and .clips[0].end == 16'
"$ff" -p "$tmp/song.ffp" state --json | jq -e '.tracks[0].clips[0].loops == 4'
"$ff" -p "$tmp/song.ffp" render "$tmp/four.wav"
test "$(stat -c %s "$tmp/four.wav")" -gt "$(stat -c %s "$tmp/once.wav")"
"$ff" -p "$tmp/song.ffp" note add t1 E2 9 0.5
"$ff" -p "$tmp/song.ffp" note list t1 --json | jq -e '.notes | length == 2 and .[0].start == 1 and .[1].start == 1'
"$ff" -p "$tmp/song.ffp" clip add t1 20 4
! "$ff" -p "$tmp/song.ffp" clip loop c1 6
! "$ff" -p "$tmp/song.ffp" clip loop c1 0
cargo test -p ff-engine --locked --test clip_loops --test realtime
rm -rf "$tmp"
```
