# e04s03 — Import audio files

## 1. Story

As an agent that has a drum loop on disk, I run `ff -p song.ffp audio import /tmp/loop.wav --start 8` and get
`{"track": "t3", "clip": "c4", "file": "audio/loop.wav", "seconds": 2.0}`: the file is copied beside the project,
a new audio track holds a clip as long as the file, and the project stays whole when `/tmp` is cleaned.

## 2. Type, risk, context

- Type: feature. Risk: P0 (files on the user's disk). BCPs: 5.
- Depends on: e04s01, e04s02.
- Shared reference: `specs/epics/e04-audio-clips-and-sampler/architecture.md` §2, §3, §7.

Accepted limits: `ff undo` removes the clip but not the copied file; a failed batch can leave a copied file in
`audio/`; files are compared by bytes only when names collide; the clip does not play until e04s04; an unsaved
live session refuses imports (`project_unsaved`).

## 3. Context

`ff-core` cannot read files or know the project folder, so an import is "prepared" before it becomes an edit:
`media::prepare_for_project` in `crates/ff-engine/src/media/import.rs` decodes the file, checks clip placement,
stores the source, and rewrites the command with the stored reference and the clip length. Then
`Document::execute` applies it like any edit, with undo. Both `Session::execute` and `route::headless`
prepare single and batched imports. The live session gets its folder from `project_path`; `-p` gets it
from its file argument.

Purpose of `route::headless`: run a command against a project file without a session — load, query or apply,
save. Contract: one load and at most one save per invocation; a batch applies all or nothing.

Files touched: `crates/ff-core/src/{registry.rs, model/document.rs}`, `crates/ff-engine/src/{media.rs,
session.rs}`, `crates/ff-cli/src/{route.rs, output.rs}`, `crates/ff-ui/src/app.rs` (reply message), CLI
snapshots, `README.md`, `AGENTS.md`.

No new external packages.

### Dependents

- `Session::execute` at `crates/ff-engine/src/session.rs:245` (every live edit and batch). Tests:
  `crates/ff-engine/tests/session.rs`, `crates/ff-cli/tests/live_session.rs`.
- `route::headless` and `absolute_file` in `crates/ff-cli/src/route.rs`. Tests: every `-p` test in
  `crates/ff-cli/tests/`, especially `clips.rs`, `patches.rs`, `open.rs`.
- `Document::execute_numbered_batch`: a batch line `audio import` must be prepared before the batch runs; a
  prepare failure aborts the batch with its line number, like a validation failure.

## 5. Requirements

#### ADDED: `audio import <file> [--track T] [--start B] [--length B]` (edit)

- Prepared as in architecture.md §2 and §7: decode check, copy into `audio/` (reuse identical, `-2` suffix for a
  different file of the same name, reference in place when already inside the project folder), `file` rewritten
  to the stored `/`-separated relative path, `seconds` filled in, `length` defaulting to `seconds × tempo / 60`
  beats rounded up to a whole tick.
- Without `--track`: adds an audio track named after the file stem and the clip on it, one undo step. With
  `--track`: Fast Forward checks that the target is an audio track before copying (`note_track` otherwise).
  It checks the e03 overlap rules with the resolved clip length before copying (`clip_overlap`).
- `--start` defaults to 0. Reply `{"track", "clip", "file", "seconds"}`; text
  `Added clip c4 (audio/loop.wav, 2.00 s) to t3.`
- Fails with `project_unsaved` (architecture.md §2) when there is no project file, `audio_copy_failed` when
  the project cannot store the audio file reference or copy, and with the e04s01 media errors for source files,
  including `audio_not_found` for a missing source.
  An unprepared `audio import` (no `seconds`) reaching core fails with `invalid_command`.
- Example: `ff audio import ~/samples/loop.wav --track t2 --start 8`.

#### MODIFIED: `route::headless` and `Session::execute`

**Before:** commands go straight to `Document::execute`.

**After:** `audio import` checks the target and prepares the source before applying the edit. In a batch,
preparation uses the tracks, clips, and tempo after earlier lines. Other commands are untouched.
`absolute_file` makes the `audio import` file absolute on the client.

#### MODIFIED: Documents

**Before:** README has no import.

**After:** README lists `audio import` and says files are copied to `audio/` beside the project and stored by
relative path; AGENTS.md adds one line on importing audio and on saving a new session before importing.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-engine/tests/media.rs` (import preparation cases, using temp folders):

- A file outside the folder is copied to `audio/tone-stereo.flac`; importing it again reuses the copy; a different
  file of the same name becomes `audio/tone-stereo-2.flac`, and a third `-3`.
- A file already at `<folder>/loops/a.wav` is referenced as `loops/a.wav` and not copied.
- An unreadable file fails with `unreadable_audio` and leaves no `audio/` folder behind.
- No folder gives `project_unsaved`; the stored reference never starts with `/` and uses `/` separators.
- `length` at tempo 120 for a 0.5 s file is 1 beat; at tempo 100 it is 0.8333… beats rounded up to a whole tick.

Checked by tests in `crates/ff-cli/tests/audio.rs`:

- `ff -p song.ffp audio import <fixture>` from another working directory copies the file, adds track `t1` named
  `tone-stereo` of kind audio and clip `c1`; the JSON reply and the text line are pinned by snapshots.
- `--track t1 --start 4` adds a second clip to the same track; `--track` naming a note track fails with
  `note_track` and leaves the project file unchanged. An overlapping clip fails with `clip_overlap` without
  copying its source, including when an earlier batch line moved the clip it would overlap.
- A batch with `track add drums --audio` and two `audio import` lines applies both; a batch whose second import
  names a missing file applies nothing and reports line 2.
- In a live session (`ff serve --no-audio --no-midi song.ffp`): `audio import` then `ff undo` removes the track and
  the clip but the copied file stays; a session started without a file fails with `project_unsaved`.
- Command and help snapshots are updated and reviewed.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=$PWD/target/debug/ff
fx=$PWD/crates/ff-engine/tests/fixtures
tmp=$(mktemp -d)
"$ff" project new "$tmp/song.ffp"
"$ff" -p "$tmp/song.ffp" audio import "$fx/tone-stereo.flac" --start 4 --json \
  | jq -e '.file == "audio/tone-stereo.flac" and .track == "t1" and .clip == "c1"'
test -f "$tmp/audio/tone-stereo.flac"
"$ff" -p "$tmp/song.ffp" clip list --json | jq -e '.clips[0].start == 4 and .clips[0].file == "audio/tone-stereo.flac"'
"$ff" -p "$tmp/song.ffp" audio import "$fx/tone-mono.wav" --track t1 --start 0 --json | jq -e '.clip == "c2"'
! "$ff" -p "$tmp/song.ffp" audio import "$PWD/Cargo.toml"
rm -rf "$tmp"
```
