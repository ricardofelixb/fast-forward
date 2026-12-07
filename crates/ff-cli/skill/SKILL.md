---
name: fast-forward
description: Use Fast Forward or `ff` to make, change, mix, or export a song, beat, or loop from a description or by ear.
metadata:
  version: "{{version}}"
---

# Fast Forward

Fast Forward is a digital audio workstation with a window for people and a command line for agents. Everything you make stays editable as `ff` project data.

This skill is version `{{version}}`. At the start of a session, run `ff skill install --json` and read this skill again if `changed` is `true`.

## Rules for every task

- Run `ff status --json` first. If the song is open in a session, drop `-p` and work in that session rather than editing its file.
- Address tracks, clips, notes, and returns by ID, never by name or list position.
- Times are in quarter-note beats, tempo in BPM, and volume in dB. Pan runs from -1 on the left to 1 on the right. Velocity runs from 1 to 127.
- Read the relevant state before writing, then read it back to verify the edit.
- Use `ff batch` for many edits, so they apply together or not at all.
- Never discard the user's unsaved work.
- Say what you measured and ask the user to listen. Don't claim the result sounds good.

Run `ff commands --json` for the full machine-readable command list, including parameters and examples.

## References

- The [command reference](references/commands.md) is generated from this binary. Add `--help` to a command to see its usage.
- The [song workflow](references/workflow.md) takes a brief from a first draft to a WAV export.
