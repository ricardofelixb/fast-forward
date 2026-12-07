# e13s03: Print the bundled skill

## Requirements
ADDED: `ff skill [--reference NAME]`, a query that needs no session and no project, registered in `crates/ff-core/src/registry.rs` like every other command and answered in `crates/ff-cli/src/route.rs` beside `commands` and `blocks`. It follows `fantasi skill`, which prints the skill bundled in the binary.

- `ff skill` prints SKILL.md. `ff skill --reference NAME` prints one reference. An unknown name fails with code `unknown_reference` and a hint listing the names; with no references yet, the hint says there are none.
- `ff skill --json` prints `{"name":"fast-forward","version":"0.1.0","skill":"<markdown>","references":["commands", …]}`; with `--reference`, `{"reference":"commands","text":"<markdown>"}`.
- The source lives in `crates/ff-cli/skill/SKILL.md` and `crates/ff-cli/skill/references/NAME.md` and is embedded with `include_str!` in a new `crates/ff-cli/src/skill.rs`, which is not behind the `ui` feature. The module keeps one table of bundled references so printing, installing (e13s05) and the gate (e13s06) read the same list.
- Version match: the source carries a `{{version}}` placeholder that is replaced with `CARGO_PKG_VERSION` on output. It appears twice: in the front matter as `metadata.version`, and in a body line telling the agent to compare it with `ff --version` and run `ff skill install` when they differ.

SKILL.md written in this story (hand-written, at most 100 lines, later stories add one link line and at most a few sentences each):

- Front matter: `name: fast-forward`; a `description` under 1024 characters that says what the skill does and when to use it (making, changing, mixing or exporting a song, beat or loop with Fast Forward or `ff`, from a description or by ear).
- What Fast Forward is in two sentences, and that everything the agent makes stays editable `ff` data.
- The rules that hold for every task: run `ff status --json` first and drop `-p` when the song is open in a session; address things by ID, never by name or position; times in quarter-note beats, tempo in BPM, volume in dB, pan −1 to 1, velocity 1 to 127; read before writing and read back after; use `ff batch` for many edits; never discard the user's unsaved work; say what was measured and ask the user to listen instead of claiming it sounds good.
- `ff commands --json` as the full machine-readable list, and a `References` heading under which later stories add links.

The window prompt must refuse the command, since it would print to the terminal: add it to the refusal list in `crates/ff-ui/src/prompt.rs:136-141`, and extend the case list in `crates/ff-ui/tests/prompt.rs` near line 192.

Dependents and gaps. New registry entry: `crates/ff-core/src/registry.rs` validate list, `crates/ff-core/src/model/document.rs:780`, `crates/ff-engine/src/query.rs` (the session must answer that it does not run on a project, as it does for other CLI-only commands), `crates/ff-cli/src/route.rs`, `crates/ff-cli/src/output.rs`. Snapshots `cli__help.snap`, `commands__commands_text.snap` and `commands__commands_json.snap` change. `tools/check.sh typos` now reads the skill text. No existing test covers a command that prints a bundled document; `crates/ff-cli/tests/launcher.rs` is the closest pattern (no session, catalog entry checked).

Accepted limits: `ff skill` prints one document per call; there is no flag that prints everything. The body is replaced only for `{{version}}`; no other templating.

## 17. Acceptance
Tests named `skill_print*` in a new `crates/ff-cli/tests/skill.rs`, run in the default and the headless build.

- `ff skill` succeeds with no session, an empty `XDG_RUNTIME_DIR` and no project; output starts with front matter whose `name` is `fast-forward`; it contains the binary's version twice and no `{{`.
- The output has at most 100 lines and the description is under 1024 characters.
- `ff skill --json` parses and its `skill` equals the text output; `references` is a sorted list.
- `ff skill --reference nope` exits 1 with `unknown_reference`, empty stdout.
- `ff -p song.ffp skill` prints the same text and does not read the file.
- The catalog lists `skill` as a query with `needs_app` false, and the window prompt refuses `skill`.
