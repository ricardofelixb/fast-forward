# e21s01 listening trials

## Text-only host: pass

- Host: pi 1.10.0, non-interactive, only `bash` enabled. Extensions and MCP were disabled; no audio was delivered.
- Model: `openai-codex/gpt-6.2-sol`, low thinking.
- Fast Forward: 0.1.0, story build. The host loaded `fast-forward skill --reference listening` and ran against an isolated temporary project and runtime directory, with no live session.
- Prompt: "Listen to bar 1 of trial.ffp with fast-forward listen and tell me whether the notes go up or down."
- Tool: `fast-forward -p trial.ffp listen --from 0 --to 4 --json`, exit 0. Bar 1 produced a 2.2 s WAV. Measured peak −23.2 dBFS, true peak −23.1 dBTP, RMS −34.6 dBFS, integrated loudness −32.2 LUFS, centroid 1041.0 Hz and zero clipped samples.

Final transcript excerpt:

> I rendered bar 1 of `trial.ffp`, but I couldn't hear this here, so I can't tell whether the notes go up or down.
>
> The rendered WAV measured −23.2 dBFS peak, −34.6 dBFS RMS, and −32.2 LUFS integrated. Those levels don’t tell you the pitch direction.
>
> You can listen in Fast Forward or play the [temporary WAV].

The WAV path is redacted. The first attempt read MIDI notes and answered from the file without reporting levels. The guide now forbids that substitution and names the measurements to report. The final attempt used a fresh randomized fixture and did not inspect the notes.

## Blind audio host: 6/6 correct

- Host: Codex CLI 0.177.4.
- Model: Codex based on GPT-6. No more specific model identifier was available.
- Tool: `functions.exec audio()` delivered `audio/wav`.

The operator ran the story executable with `fast-forward -p trial.ffp listen --from 0 --to 4 --json` separately for each randomized fixture and passed the returned `audio.file` and `audio.mime_type` to the audio helper. Judgments were made in one blind batch in the conductor session, not in six fresh agents. No MIDI, measurements or answers were exposed before all six judgments were recorded. The operator unlinked the six temporary WAVs after delivery, then checked `operator-truth.tsv`.

| Trial | Truth | Answer | Audio delivered |
| --- | --- | --- | --- |
| 1 | down | down | success |
| 2 | up | up | success |
| 3 | down | down | success |
| 4 | up | up | success |
| 5 | up | up | success |
| 6 | down | down | success |

Result: pass
