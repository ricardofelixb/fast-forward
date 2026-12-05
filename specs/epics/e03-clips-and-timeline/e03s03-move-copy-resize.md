# e03s03 — Move, copy and resize clips

## 1. Story

As an agent arranging a song, I write a phrase once and then run `ff clip copy c1 16` to use it again,
`ff clip move c2 32` or `ff clip move c2 32 --track t2` to put it somewhere else, and `ff clip length c1 8` to
give it more room, so that I rearrange a song in a few commands and never retype notes.

## 2. Type, risk, context

- Type: feature. Risk: P1. BCPs: 5.
- Depends on: e03s02.
- Shared reference: `specs/epics/e03-clips-and-timeline/architecture.md` §1, §4, §5.

Accepted limits: a copy is independent of its source (no linked copies); a clip cannot be made shorter than its
last note start, the notes have to go first; a move or copy onto a busy place fails and does not push other
clips; no split or join.

## 3. Context

After e03s02 a clip can be added and removed. This story adds the three commands that make clips worth having.
Each is a registry entry, a `validate` arm and an `apply` arm, as in e03s02. Because a note's start is a song
beat, moving a clip rewrites the starts of its notes by the same number of ticks. Note IDs stay, so a live
session that is playing treats a move as it treats `note set` on each note: a voice whose note has already
started at the playhead keeps sounding, every other voice of the clip is released (architecture.md §4).

Purpose of `live_changes` and the voice update (`crates/ff-dsp/src/mixer.rs`, `voice.rs`): carry a project edit
to the audio thread as one `Arc<Track>` swap and reconcile sounding voices. Called by `EngineInput::update` after
every edit. Contract: no allocation in the callback, live output after an edit equals a fresh render from then
on, apart from voices that were already sounding.

Files touched: `crates/ff-core/src/{registry.rs, model/document.rs, model/clip.rs}`, `README.md`, CLI snapshots,
new tests. `crates/ff-dsp` and `crates/ff-engine` change only if the new live test finds a fault.

No new external packages.

### Dependents (from the impact map)

- Edits and undo: `crates/ff-core/src/model/document.rs:91–95, 138–214, 280–305, 398–484`. Tests:
  `crates/ff-core/tests/edits.rs:53–80`, `crates/ff-core/tests/undo.rs:25, 84, 109`.
- Live edits: `crates/ff-dsp/src/mixer.rs:316–368` (`live_changes`), `crates/ff-dsp/src/voice.rs:133–174`,
  `crates/ff-engine/src/live.rs:225–251`. Tests: `crates/ff-engine/tests/live_edits.rs:56, 98`,
  `crates/ff-engine/tests/transport.rs:101` (offline parity).
- A move to another track changes two tracks in one edit; `live_changes` must send both.
- Snapshots: `crates/ff-cli/tests/snapshots/commands__commands_text.snap`, `commands__commands_json.snap`,
  `cli__help.snap`.

## 5. Requirements

#### ADDED: `clip move <clip> <start> [--track T]` (edit)

- Sets the clip's start and shifts every note in it by the same amount. With `--track`, the clip goes to that
  track with its notes. Clip and note IDs do not change.
- Fails with `unknown_clip`, `unknown_track`, `invalid_start`, or `clip_overlap` (the clip itself does not count
  as in the way). On failure nothing changes.
- Example: `ff clip move c2 32 --track t2`.

#### ADDED: `clip copy <clip> <start> [--track T]` (edit)

- Makes a new clip at `start`, on the same track or on `--track`, with the same length and a copy of every note
  at the same place inside the clip, pitch, length and velocity kept. The clip gets the next clip ID and the
  notes get the next note IDs in note order. Replies `{"clip": "c5"}`.
- Fails like `clip move`. The source is unchanged.
- Example: `ff clip copy c1 16`.

#### ADDED: `clip length <clip> <length>` (edit)

- Sets the clip's length, keeping its start and its notes.
- Fails with `invalid_length`, with `clip_overlap` when the longer clip would reach into the next one, or with
  `clip_too_short` when a note would start at or after the new end: message
  `clip c1 cannot end at beat 2: note n4 starts at beat 3.` (the last such note), hint
  `Move or remove the notes from beat 2 on first, e.g. ff note clear t1 --from 2.`
- A note that starts inside the new length and rings past it stays and is cut on playback.
- Example: `ff clip length c1 8`.

#### MODIFIED: Documents

**Before:** the README command table lists `clip add`, `clip list`, `clip remove`.

**After:** it also lists `clip move`, `clip copy` and `clip length`, with one line saying a copy gets new IDs.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-core/tests/clip_arrange.rs` (new):

- With `c1` from 0 to 4 holding `n1` at beat 1: `clip move c1 8` gives a clip from 8 to 12 with `n1` at beat 9;
  `undo` puts both back.
- `clip move c1 8 --track t2` leaves `t1` without clips and `t2` with `c1` and `n1`; `note list t2` shows `n1`.
- `clip move c1 2` (overlapping its own old place) succeeds. A move onto another clip fails with `clip_overlap`,
  names that clip, and changes nothing. `clip move c1 -4` fails with `invalid_start`.
- `clip copy c1 4` replies `c2`; `c2` runs from 4 to 8 with one note at beat 5, same pitch, length and velocity,
  and a new ID; changing the copy's note leaves `n1` as it was; one `undo` removes the copy and its notes.
- A copy of a clip with three notes gives the new notes consecutive IDs in note order, and `next_id` moves on by
  three notes and one clip.
- `clip length c1 8` gives 0 to 8; `clip length c1 1` fails with `clip_too_short` and names `n1`; with a second
  clip at beat 8, `clip length c1 12` fails with `clip_overlap`; `clip length c1 0` fails with `invalid_length`.
- A note at beat 1 of length 6 in a clip shortened to 4 beats stays, and the walk gives its end as beat 4.
- Moving a clip in ticks is exact: a note at beat 1/3 (320 ticks) moved by 1/3 beat and back has its first start.

Checked by tests in `crates/ff-engine/tests/live_clips.rs` (new), in the style of `tests/transport.rs`:

- While the engine plays at beat 2, `clip move` takes a clip from beats 4–8 to beats 8–12. The live output from
  that moment on equals the offline render of the edited project over the same frames.
- While a note of the clip is sounding, `clip move` to a later place releases it (the output decays instead of
  holding), and `clip move c1 <start> --track t2` does the same and then plays the clip with the second track's
  patch.
- While a note is sounding, `clip length` making the clip longer changes nothing that is heard.

Checked through the CLI:

- `ff commands --json` lists the three commands; the command and help snapshots are updated and reviewed.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
tmp=$(mktemp -d)
"$ff" project new "$tmp/song.ffp"
"$ff" -p "$tmp/song.ffp" track add lead
"$ff" -p "$tmp/song.ffp" track add bass
"$ff" -p "$tmp/song.ffp" clip add t1 0 4
"$ff" -p "$tmp/song.ffp" note add t1 C4 1 1
"$ff" -p "$tmp/song.ffp" clip copy c1 4 | grep -qx 'Added clip c2.'
"$ff" -p "$tmp/song.ffp" note list t1 --json | jq -e '.notes | length == 2 and .[1].start == 5 and .[1].id == "n2"'
"$ff" -p "$tmp/song.ffp" clip move c2 8 --track t2
"$ff" -p "$tmp/song.ffp" note list t2 --json | jq -e '.notes[0].id == "n2" and .notes[0].start == 9'
"$ff" -p "$tmp/song.ffp" clip length c1 8
"$ff" -p "$tmp/song.ffp" clip list t1 --json | jq -e '.clips[0].end == 8'
! "$ff" -p "$tmp/song.ffp" clip length c1 1
! "$ff" -p "$tmp/song.ffp" clip copy c1 4
rm -rf "$tmp"
```
