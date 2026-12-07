# e13s05: Install the skill for every agent

## Requirements
ADDED: `ff skill install`, registered as a session-kind command like `launcher install` and run without a session or project. It follows `fantasi skill install`: one shared copy under `~/.agents/skills`, linked into Claude Code when Claude Code is present.

Where it writes, and why:

- `$HOME/.agents/skills/fast-forward/SKILL.md` and `$HOME/.agents/skills/fast-forward/references/NAME.md` for every bundled reference, the generated `commands` reference included, each written through `ff_core::write_atomic`.
- If `$HOME/.claude` is a folder, a relative link `$HOME/.claude/skills/fast-forward` → `../../.agents/skills/fast-forward` (creating `skills/` when missing).
- `~/.agents/skills` is the Agent Skills location that pi reads (pi's `docs/skills.md`: "Pi also supports the Agent Skills locations `~/.agents/skills/`"), and that Codex and Gemini read themselves. Claude Code reads only `~/.claude/skills`, hence the link. This is how this machine already links skills: `~/Projects/orchestrator/skills_link.py:65-66` says "Codex and Gemini read ~/.agents/skills themselves; Claude needs its own links" and keeps the same two folders in step. `~/.pi/agent/skills` is not written: pi reads both, and a second copy could go stale. The orchestrator's hourly sync removes only links it made, so a real folder in `~/.agents/skills` and this link in `~/.claude/skills` are left alone (as `treg` is today).

Behaviour:

- Installing is idempotent. The reply says whether anything on disk changed: JSON `{"skill":"<path to SKILL.md>","files":["SKILL.md","references/commands.md", …],"changed":true,"claude":"linked"}`; text `Installed <folder>` or `Already up to date: <folder>`, then `Linked <path>` when a link was made or replaced.
- `claude` is `linked`, `absent` (no `~/.claude`), or `kept` when something that is not a link already sits at `~/.claude/skills/fast-forward`; then the text adds `Left <path> alone: it is not a link.` and the command still succeeds, since the shared copy is installed. An existing link is replaced, wherever it points.
- A reference file from an older version that is no longer bundled is removed from `references/`. Nothing else in the folder is touched.
- If `~/.agents/skills/fast-forward` is itself a link (a checkout linked in for development), refuse with code `skill_linked` and write nothing, so installing never edits a repository through a link.
- `HOME` must be absolute, as `crates/ff-cli/src/launcher.rs:22-30` requires for the launcher; otherwise fail with a hint.
- `ff skill install --help` prints help and installs nothing, and any extra argument is a usage error. (Fantasi 0.3.4 installs on `fantasi skill install --help`; the generated clap tree must not.)

Command-line tree. `skill` is now both a command and a group, which `crates/ff-cli/src/cli.rs` does not support: `build()` would add two subcommands named `skill`, and `branch()` makes every group require a subcommand. Change `build()` and `command_group()` so that when a group has the same name as a command, the group takes that command's summary, arguments and example and does not require a subcommand. `operation()` already resolves the path `skill` when no subcommand follows. `ff commands` lists both lines. Keep the change general (no test on the word `skill`).

SKILL.md gains one sentence: run `ff skill install --json` at the start of a session, and read the skill again when `changed` is true. With every development build at version 0.1.0, the version line alone cannot show that an installed copy is stale; `changed` can.

README: a short section after "Open the window" telling a person to run `ff skill install` once and what it writes.

Dependents and gaps. `crates/ff-cli/src/cli.rs` is the parser for every command and for the window prompt (`parse_line`), so run its unit test and `binary(cli)` help snapshots; `cli__help.snap` and the two catalog snapshots change. `crates/ff-ui/src/prompt.rs:136-141` must refuse `skill install` (case list in `crates/ff-ui/tests/prompt.rs:192`). The registry fan-out is the same as e13s03. `crates/ff-cli/tests/launcher.rs` shows the pattern for commands that write under the user's home: every test sets `HOME`, `XDG_DATA_HOME` and `XDG_RUNTIME_DIR` to a temporary folder. No existing test covers a name that is both a command and a group; add cases for `ff skill`, `ff skill --reference commands`, `ff skill install`, `ff skill instal` (usage error, nothing written) and `ff skill --help`.

Accepted limits: Unix links only, as the project targets Linux. No uninstall command and no project-local install. Agents that read neither `~/.agents/skills` nor `~/.claude/skills` can still run `ff skill`.

## 17. Acceptance
Tests named `skill_install*` in `crates/ff-cli/tests/skill.rs`, each with `HOME` set to a temporary folder, run in the default and the headless build.

- Fresh home without `.claude`: the files listed in the reply exist, SKILL.md equals `ff skill`, each reference equals `ff skill --reference NAME`, `changed` is true, `claude` is `absent`. A second run reports `changed` false and leaves modification times alone.
- Home with `.claude`: the link exists, is relative, and resolves to the installed folder. A link pointing elsewhere is replaced. A real folder at that path is kept, its contents unchanged, `claude` is `kept`.
- A stale `references/old.md` is removed; an unrelated file beside SKILL.md is kept; an edited SKILL.md is restored and `changed` is true.
- `~/.agents/skills/fast-forward` as a link to another folder: exit 1, `skill_linked`, the target folder unchanged.
- `ff skill install --help` and `ff skill instal` write nothing under the temporary home.
- Relative or missing `HOME` fails with a hint and writes nothing.
- No session is needed, and none is contacted when one runs under the test's `XDG_RUNTIME_DIR`.
- The window prompt refuses `skill install`; the catalog lists it as a session command with `needs_app` false.
