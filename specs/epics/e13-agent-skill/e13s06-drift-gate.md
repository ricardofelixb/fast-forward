# e13s06: Gate the skill against the command line

## Requirements
ADDED: checks that fail when the hand-written skill text no longer matches the command line, and a rule in AGENTS.md that sends implementers to the skill whenever a command changes. Together with the outline check from e13s04 this is the anti-drift gate:

| Drift | What catches it |
| --- | --- |
| A command is added, removed or renamed | e13s04: the outline must place every registered command exactly once |
| A parameter, range, default or example changes | Nothing to update: the reference is generated from the registry |
| The text shows an `ff` command that no longer parses | This story |
| The text mentions a removed command | This story, since every mention is written as an `ff …` code span and must parse |
| A worked example no longer does what the text says | e13s07 onwards: marked examples are run against the binary |

The parse check, as unit tests in `crates/ff-cli/src/skill.rs` (they need the crate-private `cli::build()` and `cli::operation()`, the real parser including `-p` and `--json`):

- Read every hand-written bundled file: SKILL.md, each reference source, and the prose of the commands outline.
- Collect commands from inline code spans that start with `ff ` and from fenced blocks marked `sh`. In a fenced block, join lines ending in a backslash, drop comment lines, and split on `&&`, `||`, `;` and `|`; a segment whose first word is `ff` is a command, with a trailing `< FILE` or `> FILE` removed. Other segments (`diff`, `mv`, `fantasi …`) are ignored.
- Split each command with shell quoting (`shlex`, already in the workspace and today optional behind `ui`; make it available to the headless build or to tests) and require `cli::build().try_get_matches_from` and `cli::operation` to succeed, followed by `Command::validate`.
- A fenced block marked `jsonl` is `ff batch` input: every line that is not blank or a comment must pass `Command::parse_wire`.
- Examples therefore use real values (`t1`, `song.ffp`, `C4`), never placeholders such as `<track>`. A bare group name such as `ff track` is not a command and fails; write `ff track list` or name the group in prose.
- On failure the message names the file, the line and the parser's error.

The shape check, in the same tests:

- SKILL.md has at most 100 lines; every hand-written reference source has at most 200.
- Every bundled reference is linked from SKILL.md as `references/NAME.md`, and every such link in any bundled file names a bundled reference.
- The front matter has only `name`, `description` and `metadata`, and `name` matches the install folder name used by e13s05.

Where it runs: these are ordinary tests in `ff-cli`, so `bash tools/check.sh test` and `bash tools/check.sh headless` run them, and CI runs both on every pull request (`.github/workflows/ci.yml` calls `bash tools/check.sh clippy test headless doc`). No new step and no workflow change: a separate `skill` step would run the same tests twice, and CI names its steps, so it would also need a workflow edit.

MODIFIED: `AGENTS.md`.

**Before:** nothing ties a command change to the skill, and "Driving `ff`" says "Audio clip playback is not yet available", which is no longer true (audio clips sound in `ff play`, `ff measure` and `ff render`; see `crates/ff-engine/tests/audio_playback.rs`).

**After:**
- Under "Working on Fast Forward": "When you add, remove or change a command, a parameter or a reply field, update the agent skill in `crates/ff-cli/skill/` in the same pull request: place a new command in `references/commands.md` and revise any guidance it affects. Check with `cargo nextest run -p ff-cli --locked -E 'test(skill_)'`."
- Under "Driving `ff`": a first bullet saying `ff skill` prints the agent skill and `ff skill install` installs it for pi, Codex, Gemini and Claude Code.
- The stale audio playback sentence is removed.

Dependents and gaps. `crates/ff-cli/Cargo.toml` declares `shlex` optional under `ui`; changing that must keep `bash tools/check.sh shear` and `bash tools/check.sh deny` clean. `crates/ff-core/tests/registry.rs` already proves registry examples parse through `Command::parse_text`, which is not the clap path the user types into; this story is the first test that feeds free text through the real parser. Reply field names quoted in prose (`centroid_hz`, `dirty`) are not checked here; the run checks from e13s07 on cover the ones the worked examples read.

Accepted limits: parsing proves a command is well-formed, not that its IDs exist or that it suits the situation. Commands that are not `ff` are not checked. A command named in prose without a code span is not seen, so the references always write commands as code.

## 17. Acceptance
Tests named `skill_gate*`, run in the default and the headless build.

- The bundled text passes.
- The extractor, fed small fixtures, finds commands in inline spans and `sh` blocks, honours quotes (`ff track rename t1 'lead synth'`), continuations, pipes and redirects, and ignores `text` and `json` blocks.
- The checker rejects, with file and line: an unknown command (`ff clip split c1 4`), an unknown flag, an out-of-range value, a placeholder (`ff track mute <track>`), a bare group (`ff track`), and a `jsonl` line with an unknown `cmd`.
- The shape check rejects a 101-line SKILL.md, an unlinked reference and a link to a reference that is not bundled.
- `AGENTS.md` names `crates/ff-cli/skill/` and no longer says audio clip playback is unavailable.
- `bash tools/check.sh shear` and `bash tools/check.sh typos` pass.
