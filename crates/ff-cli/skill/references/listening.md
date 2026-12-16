# Listen to the same passage before and after

Before a creative audio edit, run `fast-forward listen --json` on the passage you will change. For example, use `fast-forward -p song.ffp listen --from 0 --to 4 --json` on disk, or drop `-p` in a live session. Keep the returned `range.from.beat`, `range.to.beat`, and scope. Use `--track ID` to isolate a track even if it's muted.

After the edit, run the same range and scope again. Run `fast-forward audio compare BEFORE.wav AFTER.wav` for numbers before cleaning up the two files. For a multi-edit live turn, open `fast-forward ab start 'Tame the drums'` before editing. Listen to each side after `ab switch`, and leave `ab keep` and `ab discard` to the user. See [A/B review](session.md#leave-mix-edits-ready-for-ab-review).

## Hear what just played

Use `fast-forward listen --last 30 --json` for actual playback in a live session with audio output. `--last` counts seconds of playback, not beats or time spent stopped. It captures only the master, after A/B level matching and before click and count-in. You can listen after stopping. Opening a project clears the history.

Check `partial` for a window shorter than requested and `gaps` for dropped playback replaced by silence. Read `segments` to see where playback looped, moved or changed. `--track` always asks for a fresh render and cannot be combined with `--last`. Say whether you're describing captured playback or a fresh render. If there is no history, don't substitute a render.

## Mark a passage by voice

Suggest cues when a user wants to say "right there" during playback. Get their consent before using `input select ID` or `cue enable`. Cues are off by default and use one channel of the input they selected. Headphones help avoid playback bleed. Turn Hum off first if it is using the reader.

If `cue list --json` counts speech as `quiet`, try `cue disable` then `cue enable --gain-db 20` with the user's consent. Gain defaults to 0 dB and accepts 0 to 30 dB. It changes only the detector's minimum level, not the device, reported mic levels or playback. Check `detector.gain_db` in `cue list --json`. Use the lowest gain that works.

When the words arrive, run `fast-forward listen --cue latest --json`. `latest` checks the last 20 seconds. Use `fast-forward cue list --json` to find a still-available ID if the conversation took longer. This is captured master history, with up to one second after the start of the phrase and an eight-second total window by default. Cues mark phrase starts, not specific words. Microphone audio is not retained or returned. Confirm the passage with the user, and leave the editing decision to them. If no useful cue is available, ask for beats and use `listen --from BEAT --to BEAT` for a fresh render. Run `fast-forward cue disable` when finished.

## Deliver the audio

If your host has an audio input tool, pass it `audio.file` and `audio.mime_type`. The host might attach the file directly or build an MCP audio result such as `{"type":"audio","data":…, "mimeType":"audio/wav"}`. Describe what you heard only after the tool confirms delivery to your model. Never paste file bytes or base64 into text.

If there is no audio tool or delivery fails, say "I couldn't hear this here". When asked what you hear, don't substitute reading the project, inspecting MIDI notes, or inferring an answer from measurements. Report the WAV's measured peak in dBFS, RMS in dBFS, and integrated loudness in LUFS when available. Say whether the WAV came from captured playback or a fresh render. Ask the user to listen in Fast Forward or through the WAV path. Measurements are not hearing. Say what changed, offer options, and let the user decide.

## Clean up after use

For playback history, including `listen --cue`, and fresh renders, the consuming host cleans up the temporary WAV. Without `--out`, the WAV lives in a private temporary directory, not a cache. Keep it while a tool or the user is reading it. Delete only the returned temporary WAV as soon as the last delivery, playback, or comparison finishes, even if delivery or comparison fails. If the user will listen from the path, wait for them to finish. The temporary file expires 15 minutes after the reply, even without another `listen` call. Use `--out NEW.wav` if the user needs a lasting copy. Never delete an explicit export or an unrelated file.
