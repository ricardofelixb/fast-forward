# e13s04: Generate the command reference from the registry

## Requirements
ADDED: the first reference, `commands`, printed by `ff skill --reference commands`. Its entries are generated from `ff_core::registry()` at run time, so the text always describes the binary that printed it and no copy of the command list is checked in.

Generated, never hand-written: for each command its name, summary, usage line (the same form `ff commands` prints, through `output::usage`), each parameter with help text, type, range, unit and default, the registry example, whether it edits (and so is undoable), and whether it works only in a live session (`CommandSpec::needs_app`).

Hand-written: an outline, `crates/ff-cli/skill/references/commands.md`, that orders the reference by what the agent is trying to do and gives each section a short introduction. The sections are: session and files; reading the project; tracks; clips; notes; sounds and kits; mixer, inserts, returns and sends; automation; audio files; listening, measuring and export; keyboard and capture; app. Each section lists its commands one per line as `@ track add`; the generator replaces each such line with that command's entry. Prose in the outline says when to reach for a group and never repeats parameters. The outline has at most 120 lines excluding valid command directives.

The outline is the anti-drift hook for coverage. Rendering fails, and so does the test, when a registered command is on no `@` line, is on two, or when an `@` line names a command that is not registered. Adding, removing or renaming a command therefore cannot pass the gate until someone decides where it belongs in the skill.

SKILL.md gains its first link under `References`: `references/commands.md`, with one sentence saying it is generated from the binary and that `ff <command> --help` gives the same facts for one command.

`ff commands` and `ff commands --json` stay as they are. The JSON catalog stays the machine-readable form; this reference is the same facts ordered for reading.

Dependents and gaps. `output::usage` in `crates/ff-cli/src/output.rs:600` is private to that module and is reused here, so the usage form cannot diverge between `ff commands` and the reference. `ParamType` in `crates/ff-core/src/registry.rs:117` needs a display of range and unit that `query::command_catalog` in `crates/ff-engine/src/query.rs:399` already derives for JSON; read the catalog value instead of matching on `ParamType` a second time. `crates/ff-cli/tests/commands.rs` already asserts the catalog length equals the registry; nothing yet ties any prose to the registry, which is the gap this story closes.

Accepted limits: the reference does not describe reply fields; those are taught by the hand-written references with examples the gate runs. The outline's prose is checked for shape, not for truth.

## 17. Acceptance
Tests named `skill_commands*` in `crates/ff-cli/tests/skill.rs` and in `crates/ff-cli/src/skill.rs`, run in the default and the headless build.

- Every name in `registry()` appears exactly once as an entry heading in `ff skill --reference commands`, with its registry example and summary.
- A unit test renders an outline with one command removed, one duplicated and one unknown, and gets an error naming the command each time.
- Live-only commands are marked as such and match `needs_app` in `ff commands --json` for every command.
- Each entry's usage line equals the line `ff commands` prints for that command.
- `ff skill --json` lists `commands` under `references`, and SKILL.md links `references/commands.md`.
- The outline source has at most 120 lines excluding valid `@ <command>` directives. The rendered text contains no `@ ` line and no `{{`.
