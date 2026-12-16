# Set up the speech cue hardware trial

From the story worktree, use the tested binary at `target/debug/fast-forward`. Run this setup in Bash. It creates a disposable project and a wrapper that uses its own Fast Forward socket, project, config, cache and WAV directory. It does not open a device.

```bash
FF_BIN="$PWD/target/debug/fast-forward"
TRIAL=$(mktemp -d /tmp/ff-cue.XXXXXX)
mkdir -m 700 "$TRIAL"/{run,config,cache,wavs}
PIPEWIRE_DIR=${PIPEWIRE_RUNTIME_DIR:-${XDG_RUNTIME_DIR:-/run/user/$(id -u)}}
{
  printf '#!/usr/bin/env bash\n'
  printf 'export PIPEWIRE_RUNTIME_DIR=%q\n' "$PIPEWIRE_DIR"
  printf 'export XDG_RUNTIME_DIR=%q XDG_CONFIG_HOME=%q XDG_CACHE_HOME=%q TMPDIR=%q\n' \
    "$TRIAL/run" "$TRIAL/config" "$TRIAL/cache" "$TRIAL/wavs"
  printf 'cd %q\nexec %q "$@"\n' "$TRIAL" "$FF_BIN"
} > "$TRIAL/ff"
chmod 700 "$TRIAL/ff"
"$TRIAL/ff" project new song.ffp
"$TRIAL/ff" -p song.ffp tempo set 120
for ((beat=0; beat<32; beat+=4)); do
  "$TRIAL/ff" -p song.ffp note add t1 C4 "$beat" 0.5
  "$TRIAL/ff" -p song.ffp note add t1 G3 "$((beat+2))" 0.5
  "$TRIAL/ff" -p song.ffp note add t1 E3 "$((beat+3))" 0.5
done
printf 'Trial CLI: %s/ff\n' "$TRIAL"
```

1. When ready to use the mic, start `<trial>/ff serve song.ffp --no-midi` in one terminal. Use `<trial>/ff` instead of the installed `fast-forward` in every trial command, including commands Codex runs. In another terminal, run `loop set 0 32`, `loop on`, `input list`, `input select ID`, and `cue enable --channel 1 --gain-db 20` through the wrapper for the low-level Steinberg input. Check `cue list --json` for `enabled: true`, `input.state: active` and `detector.gain_db: 20`. Keep the device's gain unchanged. On a different mic, start at 0 dB and only add detector gain if needed. Note OS, `pipewire --version`, mic, headphones/speakers, Fast Forward commit and `codex --version`.
2. With headphones and the helper watching `status --json` at `.transport.position`, run `play`. The high note starts each bar at beats 0, 4, 8, and so on. For each of ten trials, say "right there" on the target beat. Have stock Codex run `<trial>/ff listen --cue latest --json`. Record the target beat, returned `cue.onset.beat`, `cue.uncertainty_ms`, and whether Codex received the voice input. Check that `cue.id` is new for each target. Count an unchanged ID as a miss, not a new hit. If stock Codex has no voice input, type the command after speaking and note that limitation. Wait until the returned WAV has been used before deleting only its `audio.file`.
3. On speakers, run `cue disable` then `cue enable --channel 1 --gain-db 20` to clear the counts while keeping the same gain. Play for two minutes with nobody speaking. Note cue count and `rejected` totals. If using the script's fixture, read `cue list --json` every 20 seconds and count distinct IDs so expiry cannot hide false positives. A real 120 BPM song with an eight-bar loop can replace the fixture if you want a denser bleed trial. Use a copy and record which playback you used.
4. Run `cue disable`, check that `cue list --json` has no cues, and verify that no project/cache files were created and no consumed WAVs remain. Stop the isolated server with `<trial>/ff quit --force`.

To pass, at least 8 of 10 cues must be within 0.5 beat of the target and the speaker trial must create at most one cue. The cleanup check must pass. Record the ten rows, counts, cleanup and mic-sharing result in `e21s03-hardware-cue.md` with the final line `Result: pass` or `Result: fail`. Do not include speech or WAV files in the evidence.
