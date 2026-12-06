# e05s03 — Return tracks and sends as commands

## 1. Story

As an agent, I run `ff return add verb --effect reverb`, `ff send set t1 r1 -12` and `ff send set t2 r1 -9`, and
read the whole mix with `ff mixer --json`, so that several tracks share one reverb or delay that I set up once.

## 2. Type, risk, context

- Type: feature. Risk: P1. BCPs: 8.
- Depends on: e05s01. May run in parallel with e05s02 in a separate worktree; the second to merge regenerates
  the command snapshots and adds the `master` object to the `mixer` reply if it lands first without it.
- Shared reference: `specs/epics/e05-mixer-basics/architecture.md` §1, §4, §4.1.

Accepted limits: returns are silent until e05s04 (the model, commands, undo and the `mixer` query are complete
here, the audio is not); returns cannot be renamed, soloed or reordered; sends are post-fader only; a return
cannot send to another return.

## 3. Context

Returns and sends are new document state. They follow the way tracks and clips are built: a struct in
`crates/ff-core/src/model.rs`, validation in `normalize()` (`crates/ff-core/src/model/file.rs`), commands in the
`commands!` table of `crates/ff-core/src/registry.rs` with their `Command::validate` arms, execution in
`Project::apply` (`crates/ff-core/src/model/document.rs`), a query in `handles()` and `execute()` of
`crates/ff-engine/src/query.rs`, and text in `crates/ff-cli/src/output.rs`. Return effects reuse `Block` and the
block catalog (`crates/ff-core/src/{patch.rs, blocks.rs}`): `return effect add` follows `block add`'s ID rule and
`return effect set` follows `block set`'s parsing and range checks, refusing voice-scope kinds.

Purpose of the `mixer` query and who calls it: one read of every strip's settings for agents, and later for the
mixer view (e05s06). Contract: deterministic order (tracks as in the project, returns by creation), every value
the commands can set.

Files touched: `crates/ff-core/src/{model.rs, model/file.rs, model/document.rs, registry.rs, patch.rs}`,
`crates/ff-engine/src/{query.rs, session.rs}`, `crates/ff-cli/src/output.rs`, `crates/ff-ui/src/app.rs` (the
status message for a `return` reply), `README.md`, `AGENTS.md`, CLI snapshots, new tests, and the inline test
projects that gain `returns`, `sends` and `next_id.return` (architecture.md §1): `crates/ff-core/tests/file.rs`, `crates/ff-dsp/tests/{render.rs, effects.rs, factory_kit.rs}`,
`crates/ff-cli/tests/live_session.rs`, `crates/ff-ui/tests/timeline_view.rs`.

No new external packages.

### Dependents

- Registry and routing pick up the new commands from the table: `crates/ff-cli/src/cli.rs`,
  `crates/ff-cli/src/route.rs`, `crates/ff-engine/src/ipc.rs`, `crates/ff-ui/src/prompt.rs`; tests
  `crates/ff-core/tests/registry.rs`, `crates/ff-engine/tests/ipc.rs`, `crates/ff-ui/tests/prompt.rs`.
- `crates/ff-core/src/model/document.rs` and `crates/ff-engine/src/session.rs` match `Command` exhaustively.
- The block parameter check used by `block set` (`crates/ff-core/src/patch.rs`) is shared, not copied.
- `track remove` keeps working: removing a track drops its sends with it. `track add` creates no sends.
- Command snapshots: `commands__commands_json.snap`, `commands__commands_text.snap`, `cli__help.snap`.

## 5. Requirements

#### ADDED: Returns and sends in the model

- `Return`, `Send`, `Project.returns`, `Track.sends` and `NextId.ret` as architecture.md §1, all required and
  written on every save (`[]`, `[]`, `1` in a new project; `track add` writes `"sends": []`). Every inline test
  project gains `"returns": []`, `"sends": []` on each track and `"return": 1` in `next_id`. `normalize()` checks return IDs, effect scope and IDs, send targets and levels, with
  messages naming the bad ID.
- `ParamType::ReturnId` (`r` and digits, `expected an ID such as r1`, `"type": "return_id"` in
  `ff commands --json`).

#### ADDED: Return commands

- `return add [name] [--effect KIND]`: name defaults to the ID; with `--effect`, the return starts with one block
  of that kind and its catalog defaults, except `mix` set to 1.0 (a return carries only the wet signal). Replies
  `{"return": "r1"}` (`Outcome::Return`), text `Added return r1.`
- `return remove <return>`: removes the return and every track's send to it, one undo step.
- `return volume <return> <db>`, `return pan <return> <pan>`, `return mute <return> [on|off]`: ranges and errors
  as for tracks.
- `return effect add <return> <kind> [--id ID]`: appends a block; `invalid_effect` for voice kinds, the existing
  unknown-kind and duplicate-ID errors otherwise.
- `return effect remove <return> <block>`, `return effect set <return> <block.param> <value>`: `unknown_block`
  when the block is not on that return; values checked against the catalog like `block set`.

#### ADDED: Send commands

- `send set <track> <return> <db>`: adds or changes the track's send; level in `VOLUME`. Text
  `Sent t1 to r1 at -6.0 dB.`
- `send remove <track> <return>`: `unknown_send` when the track has no send to that return.
- Sends are kept in project return order on each track.

#### ADDED: `mixer` query

- Replies architecture.md §4.1 on a file with `-p` and live. Text output: one row per strip, columns aligned:
  `t1  lead  -6.0 dB  30L  M S  r1 -12.0`; returns list their effects by ID; a `master` row comes first when the
  model has it (always after e05s02).

#### MODIFIED: Documents

**Before:** README and AGENTS.md describe tracks, clips, notes and patches.

**After:** the README command table has rows for `return …`, `send …` and `mixer`, and a sentence on returns and
post-fader sends; AGENTS.md names return IDs (`r1`) beside track and clip IDs and points to `mixer --json`.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-core/tests/returns.rs` (new):

- `return add verb --effect reverb` replies `r1`, the return has one `reverb1` block with `mix` 1.0, and
  `next_id.return` is 2; undo removes it and redo restores it as `r1`. `return add` twice gives `r1`, `r2`; after
  removing `r2`, the next is `r3`.
- `return effect add r1 osc` fails with `invalid_effect`; `return effect add r1 delay` appends `delay1`;
  `return effect set r1 delay1.time 9999` fails with the catalog range error; `return effect remove r1 delay1`
  removes it; `return effect remove r1 nope` fails with `unknown_block`.
- `send set t1 r1 -12` adds a send; setting it again changes the level, not the count; `send set t1 r9 -6` fails
  with `unknown_return`; `send remove t1 r1` removes it; removing it again fails with `unknown_send`.
- `return remove r1` removes every send to `r1` in one undo step, and undo restores the return and the sends.
- `return volume r1 9`, `return pan r1 2` fail with `invalid_volume` and `invalid_pan`; `return mute r1` toggles.
- A file with a send to a missing return, a duplicate send, or a voice block on a return fails to load and names
  the item; a file without `returns`, a track without `sends`, or a `next_id` without `return` fails with serde's
  `missing field` error naming it; save → load round-trips returns and sends.

Checked through the CLI in `crates/ff-cli/tests/returns.rs` (new) and the snapshots:

- `ff mixer --json` after the setup in the verification script matches §4.1's shape; the text form is pinned by
  a snapshot.
- `ff return add` prints `Added return r1.`; `ff send set` prints `Sent t1 to r1 at -12.0 dB.`; the
  `invalid_effect` error text is pinned.
- Over the socket: `return add` and `send set` through `ff` against `ff serve` show in `ff mixer --json`, and
  `ff undo` takes the send back (`crates/ff-cli/tests/live_session.rs`).
- `ff commands --json` lists every new command with a `return_id` parameter where it takes one; snapshots updated
  and reviewed.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
tmp=$(mktemp -d)
"$ff" commands --json | jq -e '.commands[] | select(.name == "send set") | .params[1].type == "return_id"'
"$ff" project new "$tmp/song.ffp"
"$ff" -p "$tmp/song.ffp" track add lead
"$ff" -p "$tmp/song.ffp" track add keys
"$ff" -p "$tmp/song.ffp" return add verb --effect reverb | grep -qx 'Added return r1.'
! "$ff" -p "$tmp/song.ffp" return effect add r1 osc
"$ff" -p "$tmp/song.ffp" return effect add r1 delay
"$ff" -p "$tmp/song.ffp" send set t1 r1 -12 | grep -qx 'Sent t1 to r1 at -12.0 dB.'
"$ff" -p "$tmp/song.ffp" send set t2 r1 -9
"$ff" -p "$tmp/song.ffp" mixer --json | jq -e '.returns[0].id == "r1" and (.returns[0].effects | map(.kind)) == ["reverb", "delay"] and .tracks[0].sends == [{"return": "r1", "level_db": -12}]'
"$ff" -p "$tmp/song.ffp" return remove r1
"$ff" -p "$tmp/song.ffp" mixer --json | jq -e '.returns == [] and all(.tracks[]; .sends == [])'
! "$ff" -p "$tmp/song.ffp" send set t1 r1 -6
rm -rf "$tmp"
```
