# Generate one instrument at a time

## Choose what to generate

Build drums and bass with editable Fast Forward notes, kits and patches. Use generation for a chord part, keys or a texture the arrangement needs. Full mixes from the model sound poor. It cannot sing words.

Run `fast-forward generate models --json` to find the model ID, license and maximum duration in `max_seconds`. Review the terms before the first use. Fast Forward writes the license and download progress to stderr, even with `--json`. Inference runs locally. On Linux x86-64, Fast Forward downloads ONNX Runtime on first use. On other platforms it looks for ONNX Runtime 1.31 or newer on the system loader path. `ORT_DYLIB_PATH` is only an optional override.

Use `fast-forward generate models-dir --json` to read the active `path`, whether it is `configured`, and whether it `exists`. Pass an existing directory, for example `fast-forward generate models-dir /models/audio`, to save it for future runs. Relative paths are resolved from the current directory. Use `fast-forward generate models-dir --reset` to return to the default cache. These commands do not move or delete any model files. ONNX Runtime still uses the cache.

## Write the prompt from the song

Read `fast-forward state --json` first. Start the prompt with `TrackType: Instrument`. Describe one isolated instrument, the genre, how the part should sound and move, the intended musical key, and the song's BPM. Write this for the part in front of you rather than reusing a fixed prompt. Leave out other instruments and vocals.

Takes can follow the requested tempo and start on the grid. Key adherence is mixed. Audition the take against the bass or chords before keeping it. If the pitch clashes, or the timing does not fit, try a different seed or revise the prompt and regenerate. Try several seeds and keep the best take, not a stack of near-duplicates. The default `--seed` is `0`. `--negative-prompt` only has an effect with `--cfg` above its default of `1`.

## Place and check a take

Save the song and choose an empty span on an audio track. Set `MODEL` and `PROMPT` for this part. Replace the example track, length, start and seed with ones that fit the song:

```sh
fast-forward generate --model "$MODEL" --prompt "$PROMPT" --bars 16 --track t2 --start 8 --seed 17 --json
```

Use the live session when the song is open. Otherwise add `-p song.ffp` for a saved song. Each bar is four beats at the song tempo. The reply gives you `model`, `seed`, `backend`, `seconds`, `track`, `clip` and the project-relative `file`. Fast Forward stores the WAV in `audio/` beside the project. Check the placement with `clip list --json`. In a live session, the import is one undo step. Save after you choose a take.

With no song or session, use `--seconds` and `--out` instead of `--bars`, `--track` and `--start`. The reply then gives the output `file`, `seconds`, `model`, `seed` and `backend`. Pick a new `.wav` path rather than an existing file.

Keep the generated part quieter than the drums and bass. Give it stereo width and some movement in the performance or effects, then listen in the mix. See [Mixing](mixing.md) for how to compare levels and width.
