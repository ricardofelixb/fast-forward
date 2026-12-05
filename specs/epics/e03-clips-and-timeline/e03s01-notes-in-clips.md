# e03s01 — Notes live in clips, and a v1 project opens as clips

## 1. Story

As someone with songs made in v1, I open them in the new version and they sound exactly as before, and I keep
adding notes with the commands I know, so that clips arrive without breaking anything I have. As an agent, I read
`ff state --json` and see each track's notes grouped into clips.

## 2. Type, risk, context

- Type: change to the model and file format (tracer slice). Risk: P0. BCPs: 8.
- Depends on: nothing in this epic. Builds on e01s02, e01s03, e01s07, e01s08.
- Shared reference: `specs/epics/e03-clips-and-timeline/architecture.md` §1 to §4.

Accepted limits: there is no clip command yet, so clips only come from the v1 conversion and from the placement
rule (they can be seen in `ff state --json` but not moved or removed, except by removing the track); `loops` does
not exist yet and every clip plays once; the piano roll still shows all notes of the selected track; this story
may run somewhat over 400 changed lines because `Track` has to change in every crate at once for the workspace to
compile.

## 3. Context

Today `Track` holds `notes: Vec<Note>` (`crates/ff-core/src/model.rs`), the loader accepts only
`format_version` 1 with no dispatch (`crates/ff-core/src/model/file.rs:12–23`), and both schedulers walk one
start-sorted slice per track (offline `crates/ff-dsp/src/lib.rs:129–178`, live `crates/ff-dsp/src/mixer.rs:263–310`).
This story swaps the slice for clips everywhere and keeps every visible behavior of the note commands.

Purpose of the modules it changes, and who calls them:

- `ff-core` model and file: the one description of a project. Called by every crate. Contract: private fields,
  changes only through `Document`, `ff state --json` is the file plus `revision`.
- `ff-dsp` `TrackMixer` and `LiveSchedule`: turn a track's notes into voice starts. Called by `Render` (offline)
  and `LiveEngine` (audio callback). Contract: same samples from both, nothing allocated in the callback.

Files touched: `crates/ff-core/src/{model.rs, values.rs, model/file.rs, model/document.rs}`, new
`crates/ff-core/src/model/{clip.rs, walk.rs}`, `crates/ff-dsp/src/{lib.rs, mixer.rs, voice.rs, graph.rs}`,
`crates/ff-engine/src/query.rs`, `crates/ff-cli/src/output.rs`, `crates/ff-ui/src/piano_roll.rs` and
`piano_roll/input.rs` (compile fixes only), tests and snapshots named below, `README.md` (the state example).

No new external packages.

### Dependents (from the impact map)

- Model: `crates/ff-core/src/model.rs:14–23, 59–73, 102–161`, `crates/ff-core/src/values.rs:5–37`. Tests:
  `crates/ff-core/tests/model.rs:16–55`, `crates/ff-core/tests/file.rs:10–65`.
- File: `crates/ff-core/src/model/file.rs:12–23, 53–62, 82–104, 108–163`. Tests:
  `crates/ff-core/tests/file.rs:10–65` (byte round trip), `:69–83` (old loop key), `:86–107` (foreign and future
  versions; line 95 expects version 2 to be refused and must now expect 3).
- Note edits and queries: `crates/ff-core/src/registry.rs:326–370, 541–578, 640–663`,
  `crates/ff-core/src/model/document.rs:242–248, 280–305, 398–484`. Tests: `crates/ff-core/tests/edits.rs:53–80`,
  `crates/ff-core/tests/commands.rs:7, 88`, `crates/ff-cli/tests/commands.rs:139–208`.
- Track commands and undo: `crates/ff-core/src/model/document.rs:91–95, 138–214, 228–238, 262–278, 307–310`.
  Tests: `crates/ff-core/tests/edits.rs:22`, `crates/ff-core/tests/undo.rs:25, 84, 109`,
  `crates/ff-engine/tests/session.rs:29, 119`.
- Offline render: `crates/ff-dsp/src/lib.rs:42–77, 129–205`, `crates/ff-dsp/src/render.rs:70–107, 131–165`,
  `crates/ff-engine/src/query.rs:95–144`. Tests: `crates/ff-dsp/tests/render.rs:28, 48, 72, 95, 142, 174`,
  `crates/ff-cli/tests/notes_to_wav.rs:27–95`, `crates/ff-cli/tests/effects_and_kit.rs:87, 155`,
  `crates/ff-cli/tests/measure.rs:37, 63, 94`, `crates/ff-dsp/tests/measure.rs:26–74`.
- Live playback: `crates/ff-dsp/src/mixer.rs:15–18, 66–71, 219–226, 263–310, 316–368, 399–404`,
  `crates/ff-dsp/src/graph.rs:254–258`, `crates/ff-dsp/src/voice.rs:37–49, 84–89, 133–174`,
  `crates/ff-engine/src/live.rs:143–156, 225–251, 324–337`. Tests: `crates/ff-engine/tests/transport.rs:19, 34,
  70, 90, 101` (offline parity), `crates/ff-engine/tests/live_edits.rs:56, 98`,
  `crates/ff-engine/tests/realtime.rs:22`.
- MIDI takes (must keep passing unchanged; they add notes through `note add`):
  `crates/ff-engine/src/recorder.rs:13–35`, `crates/ff-engine/tests/midi_record.rs:69, 100, 123, 156, 177, 219, 232`.
- State and lists: `crates/ff-engine/src/query.rs:64–85`, `crates/ff-cli/src/output.rs:86–100, 114–127, 177–192,
  248–289` (the CLI reads state back into `Project` even for JSON). Tests:
  `crates/ff-cli/tests/notes_to_wav.rs:48–63`, `crates/ff-cli/tests/live_session.rs:116–169` (reads
  `tracks[0].notes` from state JSON; becomes `tracks[0].clips[0].notes`).
- Piano roll: `crates/ff-ui/src/piano_roll.rs:25–69, 89–134`, `crates/ff-ui/src/piano_roll/input.rs:109–188`.
  Tests: all `crates/ff-ui/tests/piano_roll*.rs` (about 20 uses of `tracks()[0].notes()`).
- Snapshots: `crates/ff-cli/tests/snapshots/notes_to_wav__state.snap:12–14` (`3 notes`),
  `notes_to_wav__render.snap:13–14`, and any snapshot that prints the version error.

Untested today, and covered by this story: a file whose notes are not in order, and a file with bad note data
(negative start, zero length, velocity out of range).

## 5. Requirements

#### MODIFIED: Model (`ff-core`)

**Before:** a track holds one list of notes; `Track::notes() -> &[Note]`.

**After:** a track holds clips as in architecture.md §1, with the invariants listed there. `loops` is not part of
this story. `Track::clips()`, the `Clip` accessors and `Track::notes() -> Vec<&Note>` are public. `Ticks::BAR` is
four beats. `next_id` gains `clip`.

#### ADDED: The walk over sounding notes (`ff-core`)

- `Sounding`, `Cursor`, `Track::sounding`, `Track::after`, `Track::seek` and `Track::sounding_note` as in
  architecture.md §4, with `pass` always 0 in this story.
- A note that reaches past its clip's end has its sounding `end` cut at the clip's end.
- None of these allocate.

#### MODIFIED: Note commands (`ff-core`)

**Before:** `note add` inserts into the track's list; `note set` may move a note anywhere on the track.

**After:** signatures, replies and error codes of `note add`, `note set`, `note remove`, `note clear` and
`note list` are unchanged. `note add` follows the placement rule in architecture.md §2 (cases 1 to 3 and
growing; the repeat part of case 1 comes with e03s04). `note set` keeps the note in its clip, growing the clip as
the rule allows, and otherwise fails with code `outside_clip`, message
`note n3 cannot start at beat 40: its clip c1 covers beats 0 to 8.`, hint `Keep the start inside the clip.`
`note list`, `note clear` and `note remove` cover every clip of the track. A clip that loses its last note stays.

#### MODIFIED: Project file (`ff-core`)

**Before:** `format_version` 1, notes directly in tracks, any other version refused.

**After:** format version 2 as in architecture.md §3 (without `loops`). Loading dispatches on the version,
converts version 1 as described there, and refuses others with
`unsupported project format version N; expected 1 or 2`. Loading checks the invariants of §1 and reports
`note starts outside its clip` or `clips overlap on a track` through `FileError::Data`; ID and counter checks
cover `c` IDs. Clips and notes are sorted on load. Saving and `ff state --json` write version 2.

#### MODIFIED: Playback (`ff-dsp`)

**Before:** both schedulers index a track's note slice.

**After:** `TrackMixer::new` builds its events from the walk, `LiveSchedule` holds a `Cursor`, and a sounding
voice is re-checked after an edit through `Track::sounding_note`. `live_changes` sends the track when its clips
differ. Output for a project is the same samples as before for the same notes.

#### MODIFIED: Listings (`ff-engine`, `ff-cli`)

**Before:** `track list` rows have `notes`; `ff state` text prints `t1  lead  3 notes`.

**After:** `track list` rows have `"clips"` and `"notes"` counts; the text forms print both
(`t1  lead  1 clips  3 notes`). `note list` output is unchanged.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-core/tests/file.rs`:

- A v1 file with two tracks, one with notes at beats 5 and 17.5 (length 1) and one empty, loads as: track one has
  one clip `c1` from beat 4 to beat 20 holding both notes with their v1 IDs and starts; track two has no clip;
  `next_id.clip` is 2.
- Saving that project writes `"format_version": 2`, and loading the saved file gives an equal project. Saving it
  again gives the same bytes.
- A v1 file whose notes are out of order loads with them in order.
- A v1 file with a note of length 0, of negative start, or of velocity 0 fails with the v1 message.
- A v2 file with a note outside its clip, with two overlapping clips on a track, or with a repeated clip ID fails
  to load and names the reason.
- Version 3 fails with `unsupported project format version 3; expected 1 or 2`.

Checked by tests in `crates/ff-core/tests/clips.rs` (new):

- On an empty track, `note add t1 C4 17 1` makes a clip from beat 16 to 20. `note add t1 C4 21 1` then grows it
  to beat 24 (case 2). `note add t1 C4 40 1` makes a second clip from 40 to 44 (case 3).
- `note add t1 C4 2 8` into a clip from 0 to 4 grows it to beat 12; with another clip starting at beat 8 it grows
  to 8 and the note keeps length 8.
- A note at beat 15.5 with a clip starting at 16 lands in a new clip from 12 to 16.
- `note set n1 --start 40` grows a lone clip to hold the note; with a clip in the way it fails with
  `outside_clip` and changes nothing. `note set n1 --start 0` on a note in a clip that starts at 16 fails the
  same way.
- The walk yields a track's notes across two clips in song order, cuts a note that passes its clip's end, and
  `seek` then `after` visit the same notes as walking from the start.
- `undo` after a `note add` that created a clip removes the note and the clip; `redo` brings both back with the
  same IDs.

Checked by tests in `crates/ff-dsp/tests/clips.rs` (new) and existing suites:

- A project built with v1-style `note add` calls renders the same samples as the same notes loaded from a v1
  file fixture.
- A note cut by the next clip stops sounding at that clip's start (the render differs from the same note uncut).
- `crates/ff-engine/tests/transport.rs`, `live_edits.rs`, `realtime.rs` and `midi_record.rs` pass, with test code
  changed only where it reads the model's shape.

Checked through the CLI (`crates/ff-cli/tests`):

- `ff state --json` after three `note add` calls has `tracks[0].clips[0].notes` with three entries and
  `format_version` 2; the text form prints `1 clips  3 notes`.
- `ff track list --json` rows have `clips` and `notes`.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
tmp=$(mktemp -d)
cat > "$tmp/v1.ffp" <<'JSON'
{"format":"fast-forward","format_version":1,"name":"v1","tempo":120,
 "loop":{"on":false,"start":0,"end":16},
 "tracks":[{"id":"t1","name":"lead","volume_db":0.0,"muted":false,
   "notes":[{"id":"n1","pitch":60,"start":5,"length":1,"vel":100},
            {"id":"n2","pitch":64,"start":17.5,"length":1,"vel":100}]}],
 "next_id":{"track":2,"note":3}}
JSON
"$ff" -p "$tmp/v1.ffp" state --json | jq -e '.format_version == 2 and .tracks[0].clips[0].start == 4 and .tracks[0].clips[0].length == 16'
"$ff" -p "$tmp/v1.ffp" note list t1 --json | jq -e '.notes | length == 2 and .[1].start == 17.5'
grep -q '"format_version":1' "$tmp/v1.ffp"   # reading wrote nothing
"$ff" -p "$tmp/v1.ffp" note add t1 G4 21 1
jq -e '.format_version == 2 and .tracks[0].clips[0].length == 20 and .next_id.clip == 2' "$tmp/v1.ffp"
"$ff" -p "$tmp/v1.ffp" note add t1 C5 40 1
"$ff" -p "$tmp/v1.ffp" track list --json | jq -e '.tracks[0].clips == 2 and .tracks[0].notes == 4'
! "$ff" -p "$tmp/v1.ffp" note set n1 --start 60
rm -rf "$tmp"
```
