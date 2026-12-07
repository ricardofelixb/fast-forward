# Optional Fantasi takes

Fantasi is a separate program that generates audio with a local model. Fast Forward does not run it or check for it.

## When to use a take

Build with Fast Forward notes, kits and patches by default so the user can edit them. Try Fantasi for a loop or texture these tools can't make, or when the user asks for it.

## Limits to tell the user

A take is audio, not notes. You can't re-voice or rewrite it. You can place, trim, loop, turn up or down, or replace it. Fast Forward plays it at its original speed, so put the project tempo in the prompt and check the take afterwards. The model decides what goes into the take. A retry gives a different take.

## Detecting Fantasi

```sh
command -v fantasi
```

If this finds nothing, tell the user and build in Fast Forward instead. Never install Fantasi.

## Models

Never start, never install and never switch a model. If Fantasi prints `Error: no music model is running` or a line suggesting an `omarchy models …` command, show that text to the user unchanged and wait.

## Generating a take

Put the project tempo, bar count and the word "loop" in the prompt. Ask for a whole number of bars. In 4/4, the duration in seconds is `bars × 4 × 60 / tempo`. Eight bars at 110 BPM take about 17.45 seconds, so request 18 seconds and trim the extra.

```sh
fantasi generate "110 BPM tech house drum loop, 8 bars" --music --instrumental --seconds 18 --json
```

This prints `{"path": "…mp3"}`. Use the exact path from that reply. For other options, read `fantasi skill`.

## Checking the take

Use the returned path in place of `NAME.mp3`:

```sh
fast-forward audio info NAME.mp3 --json
fast-forward audio tempo NAME.mp3 --near 110 --json
```

Read `seconds` from `audio info`. Read `bpm`, `confidence` and `first_onset_s` from `audio tempo`. If `bpm` is null or differs from the project tempo by more than about 0.5 BPM, generate another take or tell the user. Don't place it and hope it lines up. Fast Forward does not time-stretch takes.

Drift in seconds is approximately `length in seconds × BPM error / project tempo`. Even a 0.1 BPM error over 60 seconds at 110 BPM amounts to about 55 ms.

## One copy in the project

Save the `.ffp` first. An unsaved live session refuses imports. Run these steps from the folder containing the `.ffp`. Use `-p song.ffp` for edits if the song is not open in a live session.

Move only a take returned by your own `fantasi generate` call in this conversation. If the user gave you the file, import it from where it is and leave the original. Fast Forward copies audio from outside the project into `audio/`.

1. Make `audio/` beside the `.ffp`. Check that the destination name is unused, and move the exact file returned by Fantasi:

   ```sh
   mkdir -p audio
   mv -- "$HOME/Music/Generated/NAME.mp3" audio/NAME.mp3
   ```

2. Once the move succeeds, import the take. Use the ID of the intended audio track. Fast Forward references files already inside the project folder in place, so there is no second copy:

   ```sh
   fast-forward audio import audio/NAME.mp3 --track t2 --start 0 --json
   ```

3. Remove only the matching Fantasi poster, which now points to a file that is gone. `STEM` is the basename of the original returned file without its extension:

   ```sh
   rm -- "$HOME/Pictures/Generated/STEM.png"
   ```

## Placing the take

Use the clip ID from the import reply. Set the offset to `first_onset_s` so the first hit lands at the clip start. Trim the clip length to a whole number of bars that fit after the offset. In 4/4, eight bars are 32 beats. Repeat a short loop to keep drift small. A long take accumulates drift. Set the gain to fit the mix.

For clip `c5` with a first onset at 0.12 seconds:

```sh
fast-forward audio offset c5 0.12
fast-forward clip length c5 32
fast-forward clip loop c5 2
fast-forward audio gain c5 -6
```

### Worked example: Place a take

Work from the folder of a saved `song.ffp` at 110 BPM in 4/4, with no live session open for it. This example starts with the stand-in `audio/take.wav` already in place and an empty audio track `t2`. Check that the take is near 110 BPM and has 32 beats of audio after its first onset before importing. The example take starts at 0.25 seconds and the import gives clip `c1`. Use the onset and clip ID from your own replies.

<!-- run: place-take -->
```sh
fast-forward audio info audio/take.wav --json
fast-forward audio tempo audio/take.wav --near 110 --json
fast-forward -p song.ffp audio import audio/take.wav --track t2 --start 0 --json
fast-forward -p song.ffp audio offset c1 0.25
fast-forward -p song.ffp clip length c1 32
fast-forward -p song.ffp clip loop c1 2
fast-forward -p song.ffp clip list --json
fast-forward -p song.ffp measure --track t2 --json
```

Check that `file` is `audio/take.wav`, the clip length is 32 beats and `silent` is `false`. Listen to the loop seam and ask the user to listen in the mix.

## A rejected take

For a take you generated, remove its clip, or use `fast-forward undo` live if the import was the last edit and is still the edit you mean to undo. List the project's audio references:

```sh
fast-forward clip remove c5
fast-forward audio list --json
```

Only when `audio/NAME.mp3` is no longer listed, delete that file. Don't undo the removal or run `fast-forward redo` past the import after deleting the file. The clip would come back without its audio.

```sh
rm -- audio/NAME.mp3
```
