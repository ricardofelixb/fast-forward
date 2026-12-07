# Targeted edits

Change the part the user asked for, then check what stayed the same. Use the live session if the song is open. For a closed project on disk, add `-p song.ffp` to the project commands, including the compare, so they use the song's tempo.

## Before, edit, after, report

1. Before the edit, capture the state and render the mix.

   ```sh
   fast-forward state --json > before.json
   fast-forward render before.wav
   ```

2. Make the smallest edit by track, clip, note or return ID. Read the IDs first with `fast-forward track list --json`, `fast-forward clip list --json` or `fast-forward note list t1 --json`.
3. Capture the state and render again. If `diff` isn't available, use any tool that compares the two JSON files.

   ```sh
   fast-forward state --json > after.json
   fast-forward render after.wav
   diff before.json after.json
   fast-forward audio compare before.wav after.wav --json
   ```

4. Report what changed by ID and bar, which bars were sample-identical in the mix, and any side effect. Give the user the renders to listen to.

In 4/4, bar N starts at beat `4 × (N - 1)`. Bar 9 runs from beat 32 up to beat 36. `audio compare` uses the same beat positions and defaults to four beats per window. Use the same render range, rate and encoding on both sides. For renders that both start at beat 32, add `--from 32` to the compare. A tempo change moves the window boundaries in seconds. Only compare renders made at the same tempo and use that tempo for the comparison.

## What each check proves

- **Project data.** `fast-forward state --json` has stable output. The diff shows which track, clip, note or setting changed. In a live session, the revision counter also advances when you edit.
- **One track's own sound.** Equal before and after readings from `fast-forward measure --track t3 --json` show the track is unchanged by those measures. Measure the same range both times. Track readings bypass the master and don't prove sample identity or what happens in the mix.
- **The rendered mix.** A window within the compared range that is absent from `changed` is sample-identical. Use this check to tell the user what stayed the same in the mix. A `level_change_db` near zero in a listed window means the levels match closely, not that the samples match.

## Keep the IDs

Use `fast-forward note set n1 --vel 80` to change a note or `fast-forward note remove n1` to remove it. Use `fast-forward automation set t1 volume 32 -60` for a time-specific change, or `fast-forward track mute t1 on` and `fast-forward track volume t1 -3` for whole-track edits. For sound edits, use `fast-forward block set darkbass filter1.cutoff 120` on a project patch only that track uses.

Edits like these keep IDs for the notes you leave in place. Bars outside the edit can stay sample-identical because the unchanged notes keep the same noise. Confirm with the comparison rather than assuming. Removing and re-adding a note or copying a clip with `fast-forward clip copy c1 36` gives notes new IDs.

## Spill to report

- A release, reverb or delay tail can carry a change into the next window.
- A sidechain compressor or the master limiter can react to the changed signal. That can change the level of other parts in the same bars or as the effect releases.
- New note IDs seed new noise on drums and noisy patches. A window can differ sample by sample with `level_change_db` within about 0.1 dB. Say "same notes, new noise", not "unchanged".
- Editing a shared patch changes every track using it. Check its users and copy it first if only one track should change. See [Sound and mix](sound-and-mix.md).

## Go back

In a live session, run `fast-forward undo` right after your own edit if it's still the newest undo step. See the [live session guide](session.md) for shared undo. For a project on disk, copy `song.ffp` before editing. Close any session using the file before copying the backup back over it.

## Drop the drums in bar 9 without changing IDs

Run the example in a fresh folder. Save the JSONL block as `dip.jsonl`. The new song has 16 bars at 120 BPM, with drums on `t1` and bass on `t3`.

Set four points in one batch. On this track, 0 dB is the original level. Hold it until just before beat 32, dip to -60 dB at 32, hold until just before 36, then restore the level at 36. If the track already has a volume lane, read it with `fast-forward automation list t1 --json` and preserve its curve outside the edit. The short ramp down can reach into bar 8 if drums are still sounding there.

Only bar 9 should appear in `changed` in this example. The state changes only in the drum track's automation and the bass readings match. The drums are 60 dB down in the bar, not silent.

<!-- run: drop-drums-keep-ids -->
```sh
fast-forward project new song.ffp
fast-forward -p song.ffp tempo set 120
fast-forward -p song.ffp track patch t1 factory:rack-studio
fast-forward -p song.ffp track add Bass --patch factory:sub-bass
fast-forward -p song.ffp clip add t1 0 4
fast-forward -p song.ffp clip add t3 0 4
fast-forward -p song.ffp note add t1 36 0 0.25
fast-forward -p song.ffp note add t1 38 1 0.25
fast-forward -p song.ffp note add t3 C2 0 1
fast-forward -p song.ffp clip loop c1 16
fast-forward -p song.ffp clip loop c2 16
fast-forward -p song.ffp state --json
fast-forward -p song.ffp measure --track t3 --json
fast-forward -p song.ffp measure --track t1 --from 32 --to 36 --tail 0 --json
fast-forward -p song.ffp render before.wav --to 64 --tail 0
fast-forward -p song.ffp batch < dip.jsonl
fast-forward -p song.ffp state --json
fast-forward -p song.ffp measure --track t3 --json
fast-forward -p song.ffp measure --track t1 --from 32 --to 36 --tail 0 --json
fast-forward -p song.ffp render after.wav --to 64 --tail 0
fast-forward -p song.ffp audio compare before.wav after.wav --json
```

<!-- file: dip.jsonl -->
```jsonl
{"cmd":"automation set","args":{"track":"t1","target":"volume","beat":31.99,"value":0}}
{"cmd":"automation set","args":{"track":"t1","target":"volume","beat":32,"value":-60}}
{"cmd":"automation set","args":{"track":"t1","target":"volume","beat":35.99,"value":-60}}
{"cmd":"automation set","args":{"track":"t1","target":"volume","beat":36,"value":0}}
```

## Remove the drums from bar 9

Run this in a separate fresh folder. The drum clip `c1` is one bar long and plays 16 times. There is no clip split command. Shorten the loop to eight passes, copy `c1` to beat 36, the start of bar 10, then loop the copy seven times. Use the ID returned by the copy, `c4` here. If you apply these edits live as separate commands, they're separate undo steps.

Bars 1 to 8 should be absent from `changed`. The drum track is silent in bar 9, though the bass is still in the mix. Bars 10 to 16 show up in `changed` with a level change near zero: the copied notes have new IDs, so the snare has a different noise pattern.

<!-- run: drop-drums-remove -->
```sh
fast-forward project new song.ffp
fast-forward -p song.ffp tempo set 120
fast-forward -p song.ffp track patch t1 factory:rack-studio
fast-forward -p song.ffp track add Bass --patch factory:sub-bass
fast-forward -p song.ffp clip add t1 0 4
fast-forward -p song.ffp clip add t3 0 4
fast-forward -p song.ffp clip add t3 32 4
fast-forward -p song.ffp note add t1 36 0 0.25
fast-forward -p song.ffp note add t1 38 1 0.25
fast-forward -p song.ffp note add t3 C2 0 1
fast-forward -p song.ffp note add t3 C2 32 1
fast-forward -p song.ffp clip loop c1 16
fast-forward -p song.ffp clip loop c2 8
fast-forward -p song.ffp clip loop c3 8
fast-forward -p song.ffp state --json
fast-forward -p song.ffp measure --track t1 --from 32 --to 36 --tail 0 --json
fast-forward -p song.ffp render before.wav --to 64 --tail 0
fast-forward -p song.ffp clip loop c1 8
fast-forward -p song.ffp clip copy c1 36
fast-forward -p song.ffp clip loop c4 7
fast-forward -p song.ffp state --json
fast-forward -p song.ffp measure --track t1 --from 32 --to 36 --tail 0 --json
fast-forward -p song.ffp render after.wav --to 64 --tail 0
fast-forward -p song.ffp audio compare before.wav after.wav --json
```
