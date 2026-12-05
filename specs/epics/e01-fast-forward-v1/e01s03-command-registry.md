# e01s03 — One registry: every command listed, validated, undoable

## 1. Story

As an agent, I ask `ff commands --json` what Fast Forward can do and get every command with its parameters, and I
can edit tracks, notes, tempo and loop with them, so that I can work without reading source code. As a developer,
I add a command in one place and the CLI, its help and its listing follow.

## 2. Type, risk, context

- Type: feature. Risk: P0. BCPs: 8.
- Depends on: e01s02.
- Shared reference: `specs/epics/e01-fast-forward-v1/architecture.md` §2.

Accepted limits: undo and redo exist in `Document` and are tested there, but separate headless `ff -p` runs do
not share an undo history (the running app in e01s07 does); `ff batch` is the way to make many edits one step;
session commands (`play`, `save`, …) join the registry in the stories that add them.

## 3. Context

After e01s02 the CLI's subcommands are written by hand in `crates/ff-cli/src` and `Command` has three variants.
This story moves the description of every command into `crates/ff-core/src/registry.rs` and makes `ff-cli` build
its clap tree from it.

Files touched: `crates/ff-core/src/{command.rs, registry.rs, document.rs, model.rs}`,
`crates/ff-cli/src/{cli.rs, output.rs, main.rs}`, `AGENTS.md`, `README.md`, the CLI snapshots under
`crates/ff-cli/tests/snapshots/`.

External packages (slopcheck): clap 4.6.10 [OK] (builder API: `clap::Command::new`, `.subcommand`, `clap::Arg::new`).

## 5. Requirements

#### ADDED: Registry (`ff-core`)

- `CommandSpec { name, kind, summary, params, example }` and `ParamSpec { name, ty, required, default, help }`
  as in architecture.md §2. `ParamType` covers: track id, note id, pitch, beats, float with min, max and unit,
  integer with min and max, on/off, text, one-of list, file path.
- `registry() -> &'static [CommandSpec]` is the single list. Every `Command` variant maps to exactly one spec, by
  an exhaustive `match`, so a variant without a spec does not compile. Every module that matches on `Command`
  starts with `#![warn(clippy::wildcard_enum_match_arm)]`, which the gate turns into an error, so a `_` arm cannot
  hide a new variant (architecture.md §6).
- One parser turns `(name, args as text)` into a `Command` using the spec, and one turns the JSON wire form into a
  `Command`. Both produce the same validation errors.
- Reason for depth: the registry is data so that the CLI, `ff commands`, the socket, the UI prompt and a later MCP
  adapter are all generated from it and cannot disagree.

#### ADDED: Edit commands

- `tempo set <bpm>`; `loop set <start> <end>` (end > start), `loop on`, `loop off`.
- `track add [name] `, `track remove <t>`, `track rename <t> <name>`, `track volume <t> <db>` (−60 to +6),
  `track mute <t> [on|off]` (no value toggles).
- `note add <track> <pitch> <start> <length> [--vel N]`, `note set <note> [--pitch P] [--start B] [--length B]
  [--vel N]` (at least one flag), `note remove <note>...`, `note clear <track> [--from B] [--to B]`.
- Note ids are unique in the project, so `note set` and `note remove` need no track.

#### ADDED: Undo and batch (`ff-core`)

- `Document::undo` and `Document::redo`, by snapshot (architecture.md §2). A new edit clears the redo list.
  Undo with nothing to undo is an error with the code `nothing_to_undo`.
- Tracks sit behind `Arc`, so a snapshot shares every unchanged track.
- `Document::execute_batch(cmds)`: all commands apply as one undo step, or none apply and the error names the
  failing line number and command.
- Undo restores ids too: undoing `track add` then redoing it yields the same id.

#### ADDED: Query commands and CLI generation (`ff-cli`)

- The clap tree is built from `registry()` at start. `ff <group> --help` and `ff <group> <command> --help` come
  from the specs and include the example.
- `ff commands`: text is one line per command (`note add <track> <pitch> <start> <length> [--vel N]   Add a note`),
  grouped. `ff commands --json` is `{"commands":[{"name","group","kind","undoable","summary","params":[{"name",
  "type","required","default","min","max","unit","values","help"}],"example"}]}`.
- `ff state` (from e01s02), `ff track list`, `ff note list <track> [--from B] [--to B]`, each with `--json`.
  Text output is aligned columns, for example `t1  lead   0.0 dB   3 notes`.
- `ff -p FILE batch` reads JSON lines from stdin (`{"cmd":"note add","args":{…}}`), applies them through
  `execute_batch` and saves once. Blank lines and lines starting with `#` are skipped.
- `AGENTS.md` (from e01s01, which holds the rules for working in the repository) gains a section of under 40
  lines on driving `ff`: start with `ff commands --json`, read the project with `ff state --json`, units and id
  conventions, `ff batch` for many edits.
- `ff commands --json` and the text of `ff commands` each have an insta snapshot, so a change to the command
  surface shows up in review as a snapshot diff.

## 17. Acceptance

- `bash tools/check.sh` passes and the pull request's `ci` check is green.
- `ff commands --json` is valid JSON and lists every command the binary accepts; each entry's `example` runs
  successfully against a fixture project (a test loops over the registry).
- For every `edit` command, a test executes it, undoes it and finds the project equal to the one before, then
  redoes it and finds it equal to the one after.
- `ff -p song.ffp track volume t1 9` exits 1 with `volume must be between -60 and 6 dB`.
- `ff -p song.ffp note set n2 --length 0.5` halves a one-beat note; `ff -p song.ffp note list t1` shows it.
- `ff -p song.ffp track mute t1` then `render` gives silence; a second `track mute t1` restores sound.
- A batch of 64 `note add` lines creates 64 notes; `Document` reports one undo step. A batch whose third line is
  invalid changes nothing and the error says `line 3`.
- `ff note --help` lists `add`, `set`, `remove`, `clear`, `list`.
- The hand-written subcommands from e01s02 are gone; the e01s02 end-to-end test still passes.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
tmp=$(mktemp -d)
"$ff" commands --json | jq -e '.commands | map(.name) | index("note add") != null'
"$ff" commands --json | jq -e '.commands[] | select(.name == "track volume") | .params[] | select(.name == "db") | .min == -60'
"$ff" project new "$tmp/song.ffp"
"$ff" -p "$tmp/song.ffp" track add lead
printf '%s\n' '{"cmd":"note add","args":{"track":"t1","pitch":"C4","start":0,"length":1}}' \
              '{"cmd":"note add","args":{"track":"t1","pitch":"E4","start":1,"length":1}}' \
  | "$ff" -p "$tmp/song.ffp" batch
"$ff" -p "$tmp/song.ffp" note set n2 --length 0.5
"$ff" -p "$tmp/song.ffp" note list t1 --json | jq -e '.notes[1].length == 0.5'
"$ff" -p "$tmp/song.ffp" loop set 0 4
"$ff" -p "$tmp/song.ffp" loop on
"$ff" -p "$tmp/song.ffp" state --json | jq -e '.loop.on == true and .loop.end == 4'
! "$ff" -p "$tmp/song.ffp" track volume t1 9
rm -rf "$tmp"
```
