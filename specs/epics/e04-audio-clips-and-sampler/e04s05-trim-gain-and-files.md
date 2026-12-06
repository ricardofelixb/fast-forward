# e04s05 — Trim, gain and the project's audio files

## 1. Story

As an agent tidying an imported take, I run `ff audio offset c4 0.35` to skip the count-in, `ff audio gain c4 -4.5`
to sit it in the mix, and `ff audio list --json` to see every file the project uses and whether it is there; when
I `ff save` the project into another folder, its audio comes along.

## 2. Type, risk, context

- Type: feature. Risk: P1. BCPs: 5.
- Depends on: e04s03. Can run in parallel with e04s04 (they share only registry rows and snapshots).
- Shared reference: `specs/epics/e04-audio-clips-and-sampler/architecture.md` §2, §6, §7.

Accepted limits: one gain value per clip (no envelopes); trimming the start is two commands (`audio offset` and
`clip move`/`clip length`) on the CLI, one key in the window (e04s06); `audio list` probes files on each call;
save-as copies only files it finds in the old folder and skips the rest silently, they stay listed as missing; no
relink or clean-up command.

## 3. Context

Clip gain and offset are stored since e04s02 and played since e04s04 (if e04s04 lands later, the values are stored
and heard once it lands). This story adds the commands that set them, the file list, and the copy on save-as.

`audio list` is a query in `crates/ff-engine/src/query.rs` that resolves each reference against the project folder
(`path.parent()`) and calls e04s01's `probe`. It lists clip references now; e04s07 adds sampler references to the
same list.

Save-as lives in `Session::execute_command` (`crates/ff-engine/src/session.rs:325`, `Command::Save`); the `-p`
path has no save-as. Before writing the project to a folder that differs from the current
`project_path`'s folder, it copies each referenced file found in the old folder to the same relative path in the new
one (`create_dir_all`, skip identical bytes, never overwrite a different file: that fails the save with
`audio_conflict`, message `audio/kick.wav already exists in the new folder with different contents.`, hint
`Move it away or save into an empty folder.`).

Purpose of `Command::Save` in the session: write the current document to a file and make it the session's file.
Contract: `dirty` is false after success; on failure nothing changes, including `project_path`.

Files touched: `crates/ff-core/src/{registry.rs, model/document.rs}`, `crates/ff-engine/src/{query.rs, session.rs,
media.rs}`, `crates/ff-cli/src/output.rs`, `crates/ff-ui/src/app.rs` (reply messages), CLI snapshots, `README.md`.

No new external packages.

### Dependents

- `Command::Save` at `crates/ff-engine/src/session.rs:325`. Tests: `crates/ff-engine/tests/session.rs`,
  `crates/ff-cli/tests/live_session.rs`, `crates/ff-cli/tests/open.rs`.
- The `save` reply (`{"command":"save"}`) gains `"copied": N`; `crates/ff-cli/src/output.rs` prints
  `Saved song.ffp (copied 2 audio files).` only when N > 0, so existing text snapshots stay.

## 5. Requirements

#### ADDED: `audio offset <clip> <seconds>` (edit)

- Sets the audio clip's offset; `0 <= seconds < file seconds`, else `invalid_offset` (`offset 3.0 is past the end
  of audio/loop.wav (2.00 s).`). A note clip fails with `note_clip` (`c1 is a note clip; it has no audio.`).
  Example: `ff audio offset c4 0.35`.

#### ADDED: `audio gain <clip> <db>` (edit)

- Sets the clip's `gain_db` in `CLIP_GAIN` (-60 to +12), else the existing out-of-range parameter error; note
  clips fail with `note_clip`. Example: `ff audio gain c4 -4.5`.

#### ADDED: `audio list` (query)

- Rows as in architecture.md §6 (`file`, `status`, `seconds`, `used_by`), sorted by file; `used_by` sorted. Works
  live and with `-p`; with no project file every row is `missing`. Text rows `audio/kick.wav  ok  1.50 s  c3`.

#### MODIFIED: `save [file]`

**Before:** writes the project file.

**After:** to another folder, first copies the referenced audio as above and replies `"copied": N`; fails with
`audio_conflict` without writing anything.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-core/tests/audio_clips.rs`:

- `audio offset c1 0.25` and `audio gain c1 -6` set the values and undo in one step each; offsets `-0.1` and the
  file length fail with `invalid_offset`; gain 13 fails; both commands on a note clip fail with `note_clip`.

Checked by tests in `crates/ff-cli/tests/audio.rs`:

- With two clips on one file and one on another, `ff -p song.ffp audio list --json` gives two rows with `ok`,
  their seconds and `used_by` `["c1","c2"]` and `["c3"]`; after deleting one file its row is `missing` with
  `seconds: null`; after overwriting one with text it is `unreadable`. The text form is pinned by a snapshot.
- In a live session (`ff serve --no-audio --no-midi`), `ff save other/song.ffp` copies `audio/` files into
  `other/audio/`, replies `copied: 2`, and `ff -p other/song.ffp render` works after the old folder is removed;
  saving again to the same folder copies 0; a different file already at `other/audio/x.wav` fails with
  `audio_conflict` and writes no project file.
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
"$ff" -p "$tmp/song.ffp" audio import "$fx/tone-mono.wav"
"$ff" -p "$tmp/song.ffp" audio offset c1 0.1
"$ff" -p "$tmp/song.ffp" audio gain c1 -4.5
"$ff" -p "$tmp/song.ffp" clip list --json | jq -e '.clips[0].offset == 0.1 and .clips[0].gain_db == -4.5'
"$ff" -p "$tmp/song.ffp" audio list --json | jq -e '.files[0].status == "ok" and .files[0].used_by == ["c1"]'
! "$ff" -p "$tmp/song.ffp" audio offset c1 5
rm -rf "$tmp"
```
