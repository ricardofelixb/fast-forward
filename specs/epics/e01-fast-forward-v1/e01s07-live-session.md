# e01s07 — A running session the CLI talks to

## 1. Story

As an agent working next to a person, I send `ff` commands to the running Fast Forward and each one lands in the
open project as one undo step, so that the person and I edit the same live project. `ff undo`, `ff redo` and
`ff save` work from the shell.

## 2. Type, risk, context

- Type: feature. Risk: P0. BCPs: 8.
- Depends on: e01s06.
- Shared reference: `specs/epics/e01-fast-forward-v1/architecture.md` §2 and §5.

Accepted limits: the session has no sound yet (e01s08) and no window (e01s10), so it starts with `ff serve`;
one running app per user and one project per app; the socket is local to the user, with no network access and
no authentication beyond file permissions; undo history is kept in memory (500 steps) and ends when the app
quits; Ctrl+C on `ff serve` discards unsaved changes.

## 3. Context

After e01s06 every command needs `-p FILE` and runs in a short-lived process. This story creates the fourth crate,
`crates/ff-engine`, with a session that owns the `Document`, and teaches `ff-cli` to route commands to it.

Files touched: new `crates/ff-engine/src/{lib.rs, session.rs, ipc.rs}`, `crates/ff-core/src/{command.rs,
registry.rs}` (session command specs), `crates/ff-cli/src/{main.rs, route.rs}`, `Cargo.toml`, `AGENTS.md`,
`README.md`.

No new external packages: the socket is `std::os::unix::net::{UnixListener, UnixStream}` and the wire form is the
JSON line from architecture.md §2.

## 5. Requirements

#### ADDED: Session (`ff-engine`)

- `Session::start(project_path: Option<PathBuf>) -> SessionHandle` spawns the session thread. It owns the
  `Document` and executes requests one at a time, in arrival order.
- `SessionHandle` is cheap to clone and offers `execute(Request) -> Reply`, `snapshot() -> Arc<Project>`,
  `status() -> Status` and `subscribe(callback)`, which is called after every change of revision or status.
- Session commands, in the registry with kind `session`: `undo`, `redo`, `save [file]`, `open [file]
  [--discard]`, `quit [--force]`; query `status`.
- Unsaved changes are `revision != saved_revision`. `open` and `quit` refuse when there are unsaved changes and
  say so, unless `--discard` or `--force` is given. `save` with no file on a project that has none fails and asks
  for a path.
- `status --json`: `{"project_path","name","revision","dirty","undo_depth","redo_depth","pid"}`.
- Queries (`state`, `track list`, `note list`, `patch show`, `measure`, …) and `render` run on the connection's
  thread against a snapshot, so a long render never blocks edits.
- Reason for depth: one thread owning the `Document` gives a total order of commands from the CLI, the UI and the
  MIDI recorder without locks around the model.

#### ADDED: Socket server (`ff-engine`)

- Path `$XDG_RUNTIME_DIR/fast-forward/ff.sock`; when `XDG_RUNTIME_DIR` is unset, `/tmp/fast-forward-<uid>/ff.sock`.
  The directory is created with mode 0700 and the socket with 0600.
- One request per line, one reply per line; a connection may send several requests in turn.
  `batch` is one request: `{"cmd":"batch","args":{"commands":[…]}}`.
- Starting a second app while one answers on the socket fails with `Fast Forward is already running (pid N).`
  A socket file that nobody answers on is removed and replaced.
- A malformed line gets an error reply and the connection stays open. A client that disconnects mid-request
  does not disturb the session.

#### ADDED: Routing (`ff-cli`)

- `ff serve [file]` starts a session without a window, prints `listening <socket path>` when ready and runs until
  `ff quit`.
- Without `-p`, every command goes to the running app. When none runs:
  `error: Fast Forward is not running. Start it with ff serve, or pass -p FILE to edit a project file.`
- `ff -p FILE …` on the file the running app has open fails with
  `FILE is open in the running app. Drop -p to edit it live.` Other files stay editable headless.
- File arguments (`save`, `open`, `render`, `patch import`, `patch export`) are made absolute by the CLI before
  they are sent, so they resolve against the caller's directory.
- Output, `--json` and exit codes are identical for a command whether it ran headless or live.
- `ff commands --json` now marks each command with `"needs_app": true` when it only works live.

## 17. Acceptance

- `bash tools/check.sh` passes and the pull request's `ci` check is green.
- With `ff serve` running on an empty project: `ff track add lead` then `ff note add t1 C4 0 1` succeed, and
  `ff state --json` shows one track with one note.
- `ff undo` removes the note, `ff redo` restores it with the same id, and a third `ff undo` after undoing both
  edits fails with `nothing to undo`.
- A `ff batch` of ten notes is one step: a single `ff undo` removes all ten.
- `ff status --json` reports `dirty` true after an edit and false after `ff save song.ffp`; the saved file loads
  with `ff -p`.
- `ff quit` with unsaved changes exits 1 and names `--force`; `ff quit --force` ends the `ff serve` process with
  exit code 0 and removes the socket.
- `ff state` with no app running exits 1 with the hint above.
- A second `ff serve` exits 1 with the running pid. After the first is killed with SIGKILL, a new `ff serve`
  starts cleanly.
- `ff -p song.ffp track add x` fails while the app has `song.ffp` open.
- The socket directory has mode 0700 and the socket 0600.
- 200 edits sent from four concurrent shells all apply; the final revision is 200 and the file validates.
- `ff measure --json` and `ff render out.wav` work against the live project.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff="$PWD/target/debug/ff"
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp/run"
mkdir -p "$XDG_RUNTIME_DIR"
! "$ff" state
"$ff" serve > "$tmp/serve.log" &
until grep -q '^listening' "$tmp/serve.log"; do sleep 0.1; done
"$ff" track add lead
"$ff" note add t1 C4 0 1
"$ff" undo
"$ff" state --json | jq -e '.tracks[0].notes | length == 0'
"$ff" redo
"$ff" status --json | jq -e '.dirty == true'
"$ff" save "$tmp/song.ffp"
"$ff" status --json | jq -e '.dirty == false'
"$ff" -p "$tmp/song.ffp" state --json | jq -e '.tracks[0].notes | length == 1'
"$ff" quit
wait
rm -rf "$tmp"
```
