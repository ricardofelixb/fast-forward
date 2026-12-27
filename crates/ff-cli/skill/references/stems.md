# Split audio into stems with Demucs

Use [Meta's Demucs](https://github.com/facebookresearch/demucs) outside Fast Forward to:

- Replace the original bass with a synth such as Diva, or EQ the separated bass to make room for the synth.
- Isolate drums to study their groove and timing, or isolate or remove vocals.
- Measure a reference track's parts separately. Use `fast-forward audio measure bass.wav --from 30 --to 46 --json` with the same range in seconds for each file.

The four-stem model has no separate synth, pad or pluck outputs. Those parts land in `other` rather than on their own tracks; expect some bleed between stems.

## Split the source file

**Ask the user before the first run.** It downloads Python packages including PyTorch (a few GB), plus model weights from Meta. Those downloads are cached and normally needed only once per machine. Separation runs locally.

Read `fast-forward clip list --json` to find the clip's `file`, `start`, `length`, `span`, `offset` and any `source_tempo`, `pitch_cents` or `swing`. Resolve `file` relative to the project folder. Split the original, untrimmed file, not a render of the clip, so each stem starts at the same point in the source file.

This command worked on Linux with an RTX 4090. Replace `<outdir>` and `<file>` with the output folder and source path; keep the quotes for paths with spaces.

```sh
uv run --python 3.12 --with demucs --with torchcodec --with numpy demucs -n htdemucs_ft --shifts 1 -o "<outdir>" "<file>"
```

Use `htdemucs_ft` by default for this workflow: the fine-tuned model bag can give better separation, but takes about four times as long as `htdemucs` (Demucs's own default). On that GPU, `htdemucs` took about 53 seconds for a nine-minute song. Add `-d cpu` after `demucs` if the GPU can't run it; expect a much slower split.

Find `drums.wav`, `bass.wav`, `vocals.wav` and `other.wav` in `<outdir>/htdemucs_ft/<name>/`, where `<name>` is the source file's basename without its extension. They're stereo, 44.1 kHz WAVs. Add `--two-stems bass` if you only need `bass.wav` and `no_bass.wav` (the rest of the mix). Use `vocals` or `drums` in place of `bass` as needed. This changes which files are written, not how long separation takes.

## Import and line up the stems

Save the project first. Copy the WAVs to a uniquely named subfolder under the project's `audio/` folder. Run the commands against the live session if the song is open, or add `-p song.ffp` when working on disk.

1. Put one audio track per stem immediately below the source track. For example, if the source is in position 3, use `fast-forward track add Bass --audio --position 4 --json` for the first stem, then insert the next at position 5. If import created tracks at the end, use `fast-forward track move t8 4` instead. Track IDs follow position; reread `fast-forward track list --json` after inserting or moving tracks.
2. Import each WAV into its stem track with the source clip's `start` and one-pass `length` in beats. Read the new clip ID from the import reply. Copy `offset` in seconds from the original file; matching both the song start and the file offset keeps the stems aligned to the same samples.
3. Copy the source BPM, pitch and swing onto every stem. Imports default to the current project BPM, so if `source_tempo` is absent on the original, call `fast-forward audio source-tempo c7` without a BPM to clear it. Convert `pitch_cents` to semitones plus cents (e.g. -185 is `-2 --cents 15`). Use `clip span` if the original is trimmed or repeated so all clips end together.

For example, for a source at beat 16 with an eight-beat pass, a twelve-beat span and a 0.35-second offset, use the new track and clip IDs in place of `t4` and `c7`:

```sh
fast-forward audio import audio/chorus-stems/bass.wav --track t4 --start 16 --length 8 --json
fast-forward audio offset c7 0.35
fast-forward audio source-tempo c7 125
fast-forward audio pitch c7 -2 --cents 15
fast-forward audio swing c7 --grid 1/16 --amount 60
fast-forward clip span c7 12
```

Read `fast-forward clip list --json` again to check the placement and settings. Match clip gain and fades if the replacement should keep them.

## Check before replacing anything

In a scratch copy, render the source alone, then all stems summed without the source, using the same `--from`, `--to` and `--rate` and `--tail 0` on both renders. Keep the gains matched and bypass inserts, sends and master processing for the check. For example, for the range above:

```sh
fast-forward render source.wav --from 16 --to 28 --rate 44100 --tail 0
# Switch from source only to all stems only.
fast-forward render stems.wav --from 16 --to 28 --rate 44100 --tail 0
fast-forward audio compare source.wav stems.wav --from 16 --json
```

Check `residual_dbfs` in the comparison. With a good reconstruction, the sum should null to well below −30 dBFS, not necessarily to silence. If it doesn't, check start and offset first. Demucs can rescale loud stems separately, and stretching or pitching stems individually can also leave a residual. Compare at native speed with pitch and swing off in the scratch copy to rule out those clip settings.

Back in the song, use `fast-forward track mute t3 on` on the source track so you don't hear the mix twice. If it holds other clips that should stay audible, move the source clip to its own audio track before muting it. For bass replacement, mute the bass stem too (or keep only `no_bass.wav`), then audition the new bass against the remaining stems.
