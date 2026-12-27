---
name: fast-forward
description: Use Fast Forward or `fast-forward` to make, import, change, mix, or export a song, beat, or loop from a description or by ear.
metadata:
  version: "{{version}}"
---

# Fast Forward

Fast Forward is a digital audio workstation with a window for people and a command line for agents. Keep your song editable in a Fast Forward project (`.ffp`).

This skill is version `{{version}}`. At the start of a session, run `fast-forward skill install --json` and read this skill again if `changed` is `true`.

## Rules for every task

- Before touching a project, run `fast-forward status --json`. If the song is open in a session, drop `-p` and work in that session rather than editing its file.
- Address tracks, clips, notes, and returns by ID, never by name or list position.
- Project ranges use quarter-note beats. `audio measure` uses seconds. Tempo is in BPM and volume in dB. Pan runs from -1 on the left to 1 on the right. Velocity runs from 1 to 127.
- Read the relevant state before writing, then read it back to verify the edit.
- Use `fast-forward batch` for many edits, so they apply together or not at all.
- Never discard the user's unsaved work.
- Say what you measured and ask the user to listen. Never say you heard audio unless an audio tool delivered it.

Run `fast-forward commands --json` for the full machine-readable command list, including parameters and examples.

## From brief to export

1. Brief: Before running commands for a new song, write down the tempo, key, length, sections, track roles and assumptions.
2. Project: Create the `.ffp`, set the tempo and assign each track a sound, such as `factory:drums`, `factory:bass` or `factory:pad`.
3. Draft: Create clips, read their IDs, then batch notes and repeat clips where needed.
4. Listen: Run `fast-forward listen` on the passage you will change, before and after the edit. Pass the WAV to your audio tool if you have one; a path is not hearing.
5. Check: Confirm the length and levels, then ask the user to listen.
6. Revise: Change one thing at a time by ID and check the result again.
7. Export: Render a WAV, check for clipping and keep the editable `.ffp` beside it.

## References

- The [command reference](references/commands.md) is generated from this binary. Add `--help` to a command to see its usage.
- For Live 11 sets, use `fast-forward import ableton SET.als --out DIR`. Follow the [conversion and repair guide](references/ableton-import.md) to check the manifest, recover gaps and compare against an original reference. A converted set is not a sound match.
- The [song workflow](references/workflow.md) takes a brief from a first draft to a WAV export.
- The [listening guide](references/listening.md) shows how to compare a passage, deliver the WAV to an audio tool, and handle a text-only host.
- In a live session, run `fast-forward ab start 'Tame the drums'` before a multi-edit mix turn and leave the comparison open for the user to review. See the [live session guide](references/session.md) for switching sides and saving after review.
- The [controller guide](references/controllers.md) covers Komplete Kontrol setup, buttons and knobs.
- The [mixing guide](references/mixing.md) shows how to pick meters, balance a song by role and set final loudness.
- To mix and master an [original instrumental for a singer](references/mixing.md#original-instrumentals-for-singers), check `~/Music/References`, balance separate tracks and leave space and headroom for the vocal. Report the comparison at delivery.
- The [scale and tuning guide](references/scale.md) shows how to check harmony, fix selected notes, match a loop and tune a one-shot.
- Use the CLI for song and sound edits: tracks, clips, notes, patches, mixer, routing, effect chains, exposed CLAP parameters and automation. Start with [commands](references/commands.md); an editor-only plugin control with no CLAP parameter cannot be addressed by ID.
- Run `fast-forward automation targets t1 --all --json` (or use `r1` or `master`) to discover controls, including which ones cannot be automated and why. The [mix automation guide](references/mix-automation.md) covers all three owners and a one-return delay throw.
- The [sound and mix guide](references/sound-and-mix.md) turns requests like “darker” or “more space” into edits you can check.
- The [targeted edits guide](references/targeted-edits.md) shows how to change one part and check which bars stayed the same.
- The [generation guide](references/generation.md) shows how to prompt, place and check one locally generated instrument part.
- The [stem splitting guide](references/stems.md) shows how to split an audio clip with Demucs and line up the stems.
