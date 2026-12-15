# Keep a song in scale

For several pitches, use `audio scale` on a WAV before importing it, `scale detect` on a project track or clip, and `scale report` to compare the whole song. For one settled pitch, use `audio fundamental` on a WAV or `tune detect` on an audio clip or kit pad. The first group estimates a key; the second measures Hz, the nearest note with octave, and cents from that note.

## Decide what needs changing

- Key detection ranks major and minor keys. Confidence is the lead over keys with a different set of notes, not a probability or proof of the tonic. D minor and F major are relative keys: same notes, different home notes. Check the alternatives and listen for where the phrase resolves. In a report, `same` matches the song key; `relative` shares its notes; `near` differs by one degree; `clash` differs by more. `unknown` (`root: null`) means no reliable key; don't transpose on a guess. For a one-shot, `hz: null` means there was no settled pitch to tune.
- Pick the intended key with `fast-forward scale set D minor`. This changes the scale, not the music. Read `fast-forward scale check --json` for off-scale stored notes and suggested pitches. Keep a blue or passing note if the tension and resolution are intentional. Use `fast-forward scale fix t3 n2` to change only that ID, or `fast-forward scale fix t3` to snap the whole track. Ties go down unless you pass `--round up`. Check again after editing.
- To snap a whole song in one live undo step, use `fast-forward batch` from the shell with one track-wide fix per flagged track. Review exceptions before you do this. For example, pipe in these lines if both `t3` and `t5` need every off-scale note snapped:

```jsonl
{"cmd":"scale fix","args":{"track":"t3"}}
{"cmd":"scale fix","args":{"track":"t5"}}
```

- For a loop, `fast-forward audio pitch c2 -2 --cents 15` sets an absolute shift of −185 cents from the source; `audio pitch c2 0` resets it. `fast-forward scale match c2` instead detects the clip as it sounds now, moves its tonic to the song root and corrects its tuning. It reports the change from the current shift (`delta_cents`) and the resulting absolute setting (`pitch_cents`). Both preserve duration. Matching preserves the source mode: E major becomes D major in a D minor song. If the mode clashes, choose another loop or change its harmony; transposing won't turn major into minor.
- For a one-shot, `fast-forward tune set c1 --to root` tunes an audio clip to the closest octave of the song root (ties go down), without changing its length. `--to D2` picks that exact note and octave and doesn't need a song scale. For a local kit pad, use `fast-forward tune set t3 --pad C2 --to root` and recheck with `fast-forward tune detect t3 --pad C2`. `C2` is the pad's receive note, not necessarily the note it plays. Pads snap to semitones and can change the sample speed. If `tune set` refuses a shared kit or sampler patch, copy it with `kit new` or `patch new` and `--from`, assign the copy to just the intended track with `track patch`, then retry.

### Read pitch and tuning replies

- `audio scale FILE --json` estimates a file's major or minor key and tuning offset in cents from A4 = 440 Hz. It includes ranked alternatives and a 12-bin chroma histogram starting at C when spectral peaks are found.
- `audio fundamental take.wav --json` measures one settled pitch without a project. `tune detect c3 --json` reads one trimmed, pitch-shifted pass. On a native instrument track, `tune detect t1 --json` probes a dry C4 hit; on a kit track, `--pad C2` selects the receive note, which may differ from `probe_note`. Hosted instruments and note clips are not supported. The reply identifies `file` or `target` and gives `hz`, the nearest sharp-spelled `note`, signed `cents`, and `confidence` (periodicity and agreement, not a probability). With no settled pitch, the first three values are `null` and `confidence` is 0.
- `tune set` defaults to the nearest octave of the scale root (ties go down). An explicit `--to` accepts a note with octave or a MIDI number. Tuning a clip preserves its duration within ±1200 cents. Omit `--pad` on a track driven by one sampler. A local kit can forward to a factory patch because tuning the pad doesn't edit the patch. The reply gives `target`, optional receive `pad`, `from_hz`, `to_note`, `delta_cents`, and the resulting `pitch_cents`, `pad_pitch` or `sampler_key`. `already_tuned` doesn't take an undo step.
- `audio pitch` shifts by up to an octave in either direction. Playback, render, measurement, spectrum and key detection use the shifted audio, but the waveform still shows the source. `clip list --json` includes `pitch_cents` only for shifted clips; `state --json` stores it on the clip's `audio` object. A long clip may take a few seconds to shift while the old audio keeps playing.
- `scale match` reports the source `detected` root and mode, `target_root`, `target_scale`, `delta_cents` and the final `pitch_cents`. Matching to within 5 cents of the same tonic returns `already_matched` without an undo step. An unclear key or a shift beyond one octave leaves the clip unchanged.

## In the window

In the command prompt, leave out `fast-forward` and `-p song.ffp`. Type `scale set D minor`, `scale check t3`, `scale fix t3 n2` (or `scale fix t3` for the whole track), `audio pitch c2 1 --cents -15`, `scale match c2`, `scale report`, `tune set c1 --to root` or `tune detect c1`. For a kit pad, type `tune set t3 --pad C2 --to root`. File and key queries use the same names: `audio scale e-minor.wav`, `scale detect c2`, `audio fundamental kick.wav`. Use a full path if the window was started from another folder.

In the piano roll, Ctrl+K snaps only the selected notes and leaves the changed notes selected. With nothing selected, it snaps the entire track, even notes in other clips. Ties go down. On an audio clip, use the clip panel's **Pitch** control to nudge by a semitone or click the value to enter an exact shift with signed cents. If an edit sounds worse, `fast-forward undo` (or `undo` in the prompt) reverts the last live edit. Separate `-p` calls don't share undo history.

## Worked example: keep the passing note and match an E minor loop

Use a fresh scratch folder with `e-minor.wav`: four one-second chords at 48 kHz, played 15 cents sharp. The test uses MIDI notes 52/59/67, 57/60/64, 59/62/66, then 52/59/67 again (E minor, A minor, B minor, E minor). Use sustained tones with clear pitches. Start with the default two empty tracks. The bass is `t3` with note clip `c1`; the import adds `t4` and audio clip `c2`. In another song, get IDs from the command replies or `track list`, `clip list` and `note list`.

The first check flags `n2` (D#2) and `n3` (G#2). Fix `n2` and keep `n3` as a passing note from G2 to A2. The second check should flag only `n3`. The imported loop starts in E minor and clashes with D minor. Try the manual shift of +85 cents first; together with the file's +15 cents, it sounds in F minor. Then match the root: expect a relative change of about −300 cents from there, and a final clip setting near −215 cents. Check `clip list` for that setting and `scale report` for `same` (D minor) on `c2`.

<!-- run: match-loop -->
```sh
fast-forward project new song.ffp
fast-forward -p song.ffp tempo set 120
fast-forward -p song.ffp scale set D minor
fast-forward -p song.ffp track add Bass --patch factory:bass
fast-forward -p song.ffp clip add t3 0 4
fast-forward -p song.ffp note add t3 D2 0 0.75
fast-forward -p song.ffp note add t3 D#2 0.75 0.25
fast-forward -p song.ffp note add t3 G#2 2 0.25
fast-forward -p song.ffp note add t3 G2 1 1
fast-forward -p song.ffp note add t3 A2 2.25 1.75
fast-forward -p song.ffp scale check --json
fast-forward -p song.ffp scale fix t3 n2 --json
fast-forward -p song.ffp scale check t3 --json
fast-forward audio scale e-minor.wav --json
fast-forward -p song.ffp audio import e-minor.wav
fast-forward -p song.ffp scale detect c2 --json
fast-forward -p song.ffp audio pitch c2 1 --cents -15
fast-forward -p song.ffp scale match c2 --json
fast-forward -p song.ffp clip list --json
fast-forward -p song.ffp scale report --json
```

## Worked example: tune a kick to the song root

Use `kick.wav` in a fresh scratch folder. Pick a dry one-shot with a settled tail, not a noise hit. This example uses a 0.65-second mono WAV at 48 kHz: a 20 ms attack at 390 Hz followed by a decaying 55 Hz tone. Measure the source before importing it. The tail should read A1, near 55 Hz, even though the attack is higher. In the new song the import creates `t3` and `c1`.

With D minor set, `root` chooses D2, the closest D to A1. Expect about +500 cents of clip shift. Measure the clip again: it should read D2 (about 73.4 Hz), within 5 cents. The original WAV stays unchanged.

<!-- run: tune-kick -->
```sh
fast-forward audio fundamental kick.wav --json
fast-forward project new kick.ffp
fast-forward -p kick.ffp scale set D minor
fast-forward -p kick.ffp audio import kick.wav
fast-forward -p kick.ffp tune set c1 --to root --json
fast-forward -p kick.ffp tune detect c1 --json
```
