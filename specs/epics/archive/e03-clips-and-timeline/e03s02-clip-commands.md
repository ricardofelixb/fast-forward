# e03s02 — Add, list and remove clips

## 1. Story

As an agent, I run `ff clip add t1 8 4` to lay an empty four-beat block on a track, `ff clip list` to see every
block of the song, and `ff clip remove c2` to take one away with its notes, so that I can shape a song in blocks
and see its structure without reading every note.

## 2. Type, risk, context

- Type: feature. Risk: P1. BCPs: 5.
- Depends on: e03s01.
- Shared reference: `specs/epics/e03-clips-and-timeline/architecture.md` §1, §5.

Accepted limits: clips cannot be moved, copied, resized or looped yet (e03s03, e03s04); `clip list` has no
`--from` and `--to`; the window shows the new commands' results only through the note counts and the piano roll.

## 3. Context

After e03s01 clips exist but only the placement rule creates them. This story adds the first clip commands the
way every command is added: one entry in the `commands!` table of `crates/ff-core/src/registry.rs`, an arm in
`Command::validate`, an arm in `Project::apply` (`crates/ff-core/src/model/document.rs`), and for the query an
entry in `handles()` and `execute()` of `crates/ff-engine/src/query.rs`. The CLI, the socket, the `:` prompt and
`ff commands --json` pick the commands up from the registry.

Purpose of the registry and who calls it: the single list of what Fast Forward can do. `ff-cli` builds its clap
tree from it, `ff-engine` routes socket requests by it, `ff-ui` parses prompt lines with it. Contract: every
`Command` variant has one spec, matched exhaustively, and `ff commands --json` describes each parameter.

Files touched: `crates/ff-core/src/{registry.rs, model/document.rs, model/clip.rs}`,
`crates/ff-engine/src/query.rs`, `crates/ff-cli/src/output.rs`, `crates/ff-ui/src/app.rs` (the status message
for a clip reply), `README.md`, `AGENTS.md`, CLI snapshots, new tests.

No new external packages.

### Dependents (from the impact map)

- Registry and routing: `crates/ff-core/src/registry.rs:143–162, 467–536`, `crates/ff-cli/src/cli.rs:8–16,
  95–146`, `crates/ff-cli/src/route.rs:64–74, 155–179, 203–210`, `crates/ff-engine/src/ipc.rs:201–235, 256–291,
  307–331`, `crates/ff-engine/src/session.rs:168–185, 222–239, 445–489`, `crates/ff-ui/src/prompt.rs:79–97`.
  Tests: `crates/ff-core/tests/registry.rs:9, 24`, `crates/ff-engine/tests/ipc.rs:82–110`,
  `crates/ff-cli/tests/live_session.rs:98`, `crates/ff-ui/tests/prompt.rs:116`.
- Queries and text output: `crates/ff-engine/src/query.rs:64–85`, `crates/ff-cli/src/output.rs:86–100, 114–127,
  248–289`.
- Snapshots that list commands and change here: `crates/ff-cli/tests/snapshots/commands__commands_text.snap:43–59`,
  `commands__commands_json.snap:815–1053, 1371`, `cli__help.snap:32–40`.
- `crates/ff-core/src/model/document.rs` matches on `Command` exhaustively
  (`#![warn(clippy::wildcard_enum_match_arm)]`), and so does `crates/ff-engine/src/session.rs`: each new variant
  needs its arm in both.

## 5. Requirements

#### ADDED: Clip ID parameter (`ff-core`)

- `ParamType::ClipId`: `c` followed by digits, with the error `expected an ID such as c1`. `ff commands --json`
  shows it as `"type": "clip_id"`.

#### ADDED: `clip add <track> <start> <length>` (edit)

- Adds an empty clip and replies `{"clip": "c3"}` (`Outcome::Clip`). Text output: `Added clip c3.`
- Fails with `unknown_track`, `invalid_start` (negative), `invalid_length` (zero or negative), or `clip_overlap`
  with the message and hint in architecture.md §5.
- Example in the registry: `ff clip add t1 8 4`.

#### ADDED: `clip list [track]` (query)

- Replies `{"clips": [{"id", "track", "start", "length", "end", "notes"}]}`, `notes` being a count, ordered by
  track as in the project and then by start. With a track, only that track's clips.
- Text output: one row per clip, `c1  t1  0  4  3 notes` (ID, track, start, length, note count), columns aligned
  as in `note list`.
- Works on a saved file with `-p` and on a live session, like `note list`.

#### ADDED: `clip remove <clip>...` (edit)

- Removes the named clips with their notes as one undo step. An unknown or repeated ID fails with `unknown_clip`
  or `duplicate_clip` and removes nothing.

#### MODIFIED: Reply messages

**Before:** the CLI and the window know the reply keys `track`, `note`, `tempo`, `applied`, `command`.

**After:** both also know `clip`, and print `Added clip c3.`

#### MODIFIED: Documents

**Before:** `README.md` and `AGENTS.md` describe tracks and notes.

**After:** the README command table has a row for the three clip commands and one sentence on what a clip is and
how `note add` chooses one; `AGENTS.md` "Driving `ff`" names clip IDs (`c1`) beside track and note IDs and points
to `clip list --json`.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-core/tests/clip_commands.rs` (new):

- `clip add t1 8 4` on an empty track replies `c1`; the track has one clip from 8 to 12 with no notes;
  `next_id.clip` is 2. `undo` removes it and `redo` restores it as `c1`.
- `clip add t1 10 4` then fails with `clip_overlap` and names `c1` and its beats; `clip add t1 12 4` (touching)
  succeeds.
- `clip add t1 -1 4`, `clip add t1 0 0` and `clip add t9 0 4` fail with `invalid_start`, `invalid_length` and
  `unknown_track`.
- `note add t1 C4 9 1` goes into `c1` and creates no clip.
- `clip remove c1 c2` removes both and their notes in one undo step; `clip remove c1 c9` fails with
  `unknown_clip`, lists the clips that exist, and removes nothing; `clip remove c1 c1` fails with
  `duplicate_clip`.
- A batch of `clip add` and `note add` lines is one undo step, and fails as a whole when one line overlaps.
- `Command::parse_text("clip add", &["t1", "x1", "4"])` and a clip ID `n1` are refused by the parser.

Checked through the CLI in `crates/ff-cli/tests/clips.rs` (new) and the snapshots:

- `ff clip list --json` after two `clip add` calls and one `note add` gives two rows with the right `track`,
  `start`, `length`, `end` and `notes`; `ff clip list t2 --json` gives only that track's rows; the text form is
  pinned by a snapshot.
- `ff clip add` prints `Added clip c1.`; the overlap error text is pinned by a snapshot.
- `ff commands --json` lists `clip add`, `clip list` and `clip remove` with a `clip_id` parameter; the command
  and help snapshots are updated and reviewed.
- Over the socket: `clip add` through `ff` against `ff serve` shows in `ff state --json`, and `ff undo` takes it
  back (`crates/ff-cli/tests/live_session.rs`).

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
tmp=$(mktemp -d)
"$ff" commands --json | jq -e '[.commands[].name] | index("clip add") != null and index("clip list") != null and index("clip remove") != null'
"$ff" commands --json | jq -e '.commands[] | select(.name == "clip remove") | .params[0].type == "clip_id"'
"$ff" project new "$tmp/song.ffp"
"$ff" -p "$tmp/song.ffp" track add lead
"$ff" -p "$tmp/song.ffp" clip add t1 8 4 | grep -qx 'Added clip c1.'
"$ff" -p "$tmp/song.ffp" note add t1 C4 9 1
! "$ff" -p "$tmp/song.ffp" clip add t1 10 4
"$ff" -p "$tmp/song.ffp" clip add t1 12 4
"$ff" -p "$tmp/song.ffp" clip list --json | jq -e '.clips | length == 2 and .[0].id == "c1" and .[0].notes == 1 and .[1].end == 16'
"$ff" -p "$tmp/song.ffp" clip remove c1
"$ff" -p "$tmp/song.ffp" note list t1 --json | jq -e '.notes == []'
! "$ff" -p "$tmp/song.ffp" clip remove c1
rm -rf "$tmp"
```
