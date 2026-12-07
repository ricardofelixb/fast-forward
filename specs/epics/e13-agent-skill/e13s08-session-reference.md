# e13s08: Teach working beside the user's live session

## Requirements
ADDED: the hand-written reference `crates/ff-cli/skill/references/session.md`, linked from SKILL.md. The user opens the window only to play the keys, and what they play must land in the project the agent is working on, so the agent has to know whether a session holds the song and act through it.

What the reference teaches:

- Which mode you are in. `fast-forward status --json` either fails with "Fast Forward is not running" (work on disk with `-p song.ffp`) or returns `project_path`, `revision`, `dirty`, `undo_depth` and the transport. When `project_path` is the song, drop `-p`: an edit with `-p` is refused with "is open in the running app. Drop -p to edit it live." A read with `-p` shows the saved file, not the live project.
- Who starts a session. The user runs `fast-forward open song.ffp` for the window. The agent may start `fast-forward serve song.ffp` in the background to play a draft through the speakers; `fast-forward serve --no-audio --no-midi` opens no devices. There is one session per user.
- The user's playing. `fast-forward midi list`, `fast-forward track arm t1`, `fast-forward click on`, `fast-forward record`, `fast-forward stop`. Each take is one undo step in the shared history. The agent does not need the window for any of it.
- Staying in step. Note `revision` after your own edit. If it is higher the next time, the user changed something: read `fast-forward state --json` again before editing, and expect new clip and note IDs. `fast-forward undo` undoes the last step whoever made it, so undo only straight after your own edit, with the revision you noted.
- Saving. `dirty` means unsaved edits. `fast-forward save` writes them; a new session must be saved before `fast-forward audio import`. Never run `fast-forward quit --force` or `fast-forward open other.ffp --discard` unless the user asked; Ctrl+C in the server discards unsaved work.
- On disk, separate `-p` runs share no undo, so copy the file before a risky edit.

Facts confirmed in the walk-through: the refusal text above, `revision` rising with each edit, shared `fast-forward undo` and `fast-forward redo`, `fast-forward save` clearing `dirty`, and `fast-forward play` and `fast-forward stop` in a session without audio.

A live worked example, `<!-- run: live-edit live -->`: the harness from e13s07 gains a `live` mark that starts `fast-forward serve --no-audio --no-midi` on a saved project with a private `XDG_RUNTIME_DIR` (as `crates/ff-cli/tests/support/live.rs` does) before running the block and quits it afterwards. The block reads status, edits without `-p`, reads back and saves.

SKILL.md keeps its one-line rule and gains the link.

Dependents and gaps. `crates/ff-cli/tests/live_session.rs` and `open.rs` already cover the refusal, undo sharing and save; this story adds no behaviour, only the documented sequence run end to end. The harness change is used again by e13s10.

Accepted limits: no hardware. Recording is described but not run, since a take needs MIDI input; `crates/ff-engine/tests/midi_record.rs` covers it with a fake device. The reference does not cover the window's own controls.

## 17. Acceptance
Tests named `skill_session*`, plus `skill_gate*` and `skill_print*`.

- `fast-forward skill --reference session` prints the reference with the six topics above.
- `run: live-edit` runs clean against a session without devices. Afterwards the test checks: `revision` rose by the number of edits in the block, `dirty` is false after the save, and the saved file read with `-p` shows the edit.
- In the same session an edit with `-p song.ffp` exits 1 with the quoted refusal, and the quoted "not running" text matches what `fast-forward status` prints with no session.
- No session is left running and nothing is written outside the temporary folder.
