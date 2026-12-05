# e04s02 — Audio tracks

## 1. Story

As an agent arranging a song, I run `ff track add drums --audio` to get a track that holds audio clips, and the
existing clip commands move, copy, loop, resize and remove audio clips the way they do note clips, while every
command that only makes sense for notes refuses an audio track with a clear error.

## 2. Type, risk, context

- Type: feature. Risk: P0 (project file shape). BCPs: 8.
- Depends on: nothing. Can run in parallel with e04s01.
- Shared reference: `specs/epics/e04-audio-clips-and-sampler/architecture.md` §1, §6 (row fields), §9.

Accepted limits: a track's kind is fixed when it is added (no conversion); an audio track keeps an unused `patch`
field; audio clips cannot be added here without a file, which is e04s03's `audio import`, so tests build audio
clips by loading a project file; nothing plays yet (e04s04).

## 3. Context

This story changes only `ff-core`, the list rows and the test projects. It adds `TrackKind` to `Track` and
`AudioClip` to `Clip` as **required** fields (architecture.md §1): no serde default, written on every save, and
a file missing either fails to load. The file stays version 2 and nothing converts old data; there is none. So
this story also updates, in place, every fixture and inline test project that spells out a project file or a
clip (list in architecture.md §1), adding `"kind": "notes"` to each track and `"audio": null` to each clip.
`normalize()` enforces that a track's clips match its kind. The kind guards live in
`Project::apply` so the CLI, the socket and the window all get them.

`Clip` derives `Eq` today; `AudioClip` holds `f64` fields, so `Clip` keeps `PartialEq` only (`Track` already
does). If something needs `Clip: Eq`, keep `Eq` by storing `offset` and `gain_db` behind a type with a manual
`Eq` on the bit pattern, and say so in the pull request.

`clip copy` of an audio clip copies its `audio` value. `clip length` on an audio clip has no note check.
`clip move`/`clip copy --track` to a track of the other kind fails.

Files touched: `crates/ff-core/src/{model.rs, model/clip.rs, model/file.rs, model/document.rs, registry.rs}`,
`crates/ff-engine/src/{query.rs, live.rs}` (`first_track`, list rows), `crates/ff-cli/src/output.rs`, CLI
snapshots, `README.md`, `AGENTS.md`, and the inline test projects in `crates/ff-core/tests/{file.rs,
clip_loops.rs}`, `crates/ff-dsp/tests/{render.rs, effects.rs, factory_kit.rs}`,
`crates/ff-cli/tests/live_session.rs`, `crates/ff-ui/tests/{timeline_view.rs, piano_roll_view.rs}`.

No new external packages.

### Dependents

- Project file: `crates/ff-core/src/model/file.rs:122` `normalize()`. Tests: `crates/ff-core/tests/file.rs`,
  `crates/ff-core/tests/model.rs` (round trip of every repo file).
- Clip edits: `crates/ff-core/src/model/document.rs:261` (`ClipMove`), `:265` (`ClipCopy`), the `ClipAdd`,
  `NoteAdd`, `NoteSet`, `NoteClear`, `TrackPatch`, `TrackArm` arms. Tests: `crates/ff-core/tests/clip_arrange.rs`,
  `clip_commands.rs`, `clip_loops.rs`, `edits.rs`, `undo.rs`.
- MIDI takes: the record path in `crates/ff-engine/src/live.rs` that commits notes to the armed track. Tests:
  `crates/ff-engine/tests/record_clips.rs`, `midi_record.rs`.
- `first_track` at `crates/ff-engine/src/live.rs:619`. Tests: `crates/ff-engine/tests/midi_input.rs`.
- `track list` and `clip list` rows in `crates/ff-engine/src/query.rs:71`, `:150`. Tests:
  `crates/ff-cli/tests/clips.rs` snapshots.
- Inline test projects and clips (they stop loading until updated): `crates/ff-core/tests/file.rs:74`, `:117`,
  `:121`, `crates/ff-core/tests/clip_loops.rs:155`–`:186`, `crates/ff-dsp/tests/{render.rs, effects.rs,
  factory_kit.rs}`, `crates/ff-cli/tests/live_session.rs`, `crates/ff-ui/tests/timeline_view.rs`,
  `crates/ff-ui/tests/piano_roll_view.rs:11`, `:13`, `:25`. Grep `"volume_db"` and `"loops"` under
  `crates/*/tests` for any added since.
- e05 (planned in parallel) adds required `pan`, `soloed`, `sends` to `Track` in the same struct and
  `normalize()`; if it landed first, its fields are already in those test projects and this story adds `kind` and
  `audio` beside them. architecture.md §9.

## 5. Requirements

#### ADDED: `TrackKind` and `AudioClip` (`ff-core`)

- `Track.kind: TrackKind` (`notes`, `audio`), required, no serde default, written after `name`. `Track::kind()`.
  `Project::new` and `track add` set `notes` explicitly.
- `Clip.audio: Option<AudioClip>`, required key, written after `loops` on every clip: `null` on note clips.
  Read with `#[serde(deserialize_with = ...)]` calling `Option::<AudioClip>::deserialize` and no `default`, so a
  missing key is serde's ``missing field `audio` `` error; no `skip_serializing_if`. `AudioClip { file, seconds, offset, gain_db }` with getters, as in
  architecture.md §1. `pub const CLIP_GAIN: RangeInclusive<f64> = -60.0..=12.0` in `registry.rs`.
- `normalize()` rejects, with the existing invalid-project error naming the clip: an audio clip on a note track,
  a note clip or a note on an audio track, an absolute or `..` path, an empty or over-255-byte path,
  `seconds <= 0`, `offset` outside `0..seconds`, `gain_db` outside `CLIP_GAIN`.

#### MODIFIED: `track add [name] [--patch P] [--audio]` (edit)

**Before:** adds a note track with a patch.

**After:** `--audio` (switch) adds an audio track; `--audio` with `--patch` fails with `invalid_command`
(`an audio track has no patch.`). Reply unchanged: `{"track": "t2"}`. Example: `ff track add drums --audio`.

#### ADDED: kind guards

- `audio_track` and `note_track` errors with the messages and hints of architecture.md §1, for `clip add`,
  `note add`, `note set --track`, `note clear`, `track patch`, `track arm` on an audio track, and `clip move` /
  `clip copy --track` to a track of the other kind. Nothing changes on failure.
- A MIDI take while an audio track is armed is impossible: `track arm` refuses it, and the default armed track is
  the first note track (`first_track` skips audio tracks; `None` when there is none).

#### MODIFIED: list rows

- `track list --json` rows gain `"kind": "notes" | "audio"`; text rows show `audio` after the name of an audio
  track. `ff state --json` carries `kind` through the track's serde form.
- `clip list --json` rows of audio clips gain `"file"`, `"offset"`, `"gain_db"` (and keep `"notes": 0`); text rows
  show the file name instead of the note count.

#### MODIFIED: Documents

**Before:** README and AGENTS.md describe one kind of track.

**After:** both say a track holds notes or audio, and that note commands refuse audio tracks.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-core/tests/audio_clips.rs` (new), loading projects from JSON where they need an
audio clip:

- A saved project writes `"kind": "notes"` on each note track and `"audio": null` on each note clip; an audio
  clip round-trips field for field.
- A saved project with `kind` removed from a track fails to load with ``missing field `kind` ``; with `audio`
  removed from a clip it fails with ``missing field `audio` ``. Both in the style of
  `crates/ff-core/tests/clip_loops.rs:157`.
- Every inline test project listed in §3 is updated in place and its test passes; no test keeps a project
  without the new fields.
- `track add drums --audio` makes an audio track; `undo` removes it; `--audio --patch keys` fails.
- Each `normalize()` rejection above has a case, and the error names the clip.
- On an audio track `t2`: `clip add t2 0 4`, `note add t2 C4 0 1`, `note clear t2`, `track patch t2 keys` and
  `track arm t2` fail with `audio_track`, the message and the hint of architecture.md §1.
- `clip move c1 8 --track t1` of an audio clip onto a note track fails with `note_track`; a note clip onto an
  audio track fails with `audio_track`; both change nothing.
- `clip copy` of an audio clip at offset 0.25 and gain -3 gives a clip with the same file, seconds, offset and
  gain and a new ID; `clip loop`, `clip length` and `clip remove` work on audio clips and undo in one step each.

Checked by tests in `crates/ff-engine/tests/midi_input.rs` (one new case):

- In a project whose first track is an audio track, the armed track is the first note track.

Checked through the CLI (`crates/ff-cli/tests/clips.rs`):

- `track list --json` shows `kind`; `clip list` text and JSON for an audio clip are pinned by snapshots; command
  and help snapshots are updated and reviewed.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
tmp=$(mktemp -d)
"$ff" project new "$tmp/song.ffp"
"$ff" -p "$tmp/song.ffp" track add keys
"$ff" -p "$tmp/song.ffp" track add drums --audio
"$ff" -p "$tmp/song.ffp" track list --json | jq -e '.tracks[1].kind == "audio" and .tracks[0].kind == "notes"'
! "$ff" -p "$tmp/song.ffp" clip add t2 0 4
! "$ff" -p "$tmp/song.ffp" track patch t2 init
jq -e '.tracks[1].kind == "audio"' "$tmp/song.ffp"
"$ff" -p "$tmp/song.ffp" clip add t1 0 4
jq -e '.tracks[0].clips[0] | has("audio") and .audio == null' "$tmp/song.ffp"
jq 'del(.tracks[0].kind)' "$tmp/song.ffp" > "$tmp/nokind.ffp"
! "$ff" -p "$tmp/nokind.ffp" track list --json
rm -rf "$tmp"
```
