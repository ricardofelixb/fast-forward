# From brief to export

Already have the backing track? Follow [Original instrumentals for singers](mixing.md#original-instrumentals-for-singers) to mix and master it from stems or a stereo file, then check the export below.

## 1. Brief

Before running any command, turn the request into a short written plan: tempo in BPM, musical key, length in bars, sections, and each track's role. Infer what you can and state your assumptions. Ask only if a wrong guess would waste the draft.

For the example below: assume C minor, 124 BPM and four bars in 4/4. Make one four-bar section with a kit for the beat, a bass for the low end, and a pad for chords. Leave the audio track empty.

## 2. Project

Run `fast-forward status --json` before editing. If the song is already open, work in its session and leave off `-p`. For a new song on disk, use `fast-forward project new song.ffp`. It starts with note track `t1` and audio track `t2`.

Set the tempo with `fast-forward -p song.ffp tempo set 124`. Assign a factory kit such as `factory:drums` with `fast-forward -p song.ffp track patch t1 factory:drums`. Use `fast-forward -p song.ffp track add Bass --patch factory:sub-bass` to add a note track with a sound. Discover factory kits with `fast-forward -p song.ffp patch list --kind kit --origin factory --json`.

## 3. Draft

Write one JSON object per line, with a `cmd` string and an `args` object. Feed the JSONL file to `fast-forward -p song.ffp batch` on stdin, as in the example below. Either every edit applies or none does. In a live session the whole batch is one undo step.

The JSON batch reply is only `{"applied":N}`. Create clips first, then read `id` and `track` from `fast-forward -p song.ffp clip list --json` before writing the notes batch. `note add` takes a track ID and a start in song beats, so put each note inside its intended clip. Use the returned clip IDs to repeat material with `fast-forward -p song.ffp clip loop c1 4` or place an independent copy with `fast-forward -p song.ffp clip copy c3 8`. Don't write the same notes twice.

Use `fast-forward -p song.ffp clip span c1 10` to stop a four-beat clip halfway through its third pass. `clip span` trims or extends the arrangement without changing the content. `clip length` sets the length of one pass; `clip loop` sets the span to a whole number of passes. In `clip list --json`, `length` is one pass, `span` is the arrangement duration, and `loops` counts passes that start, including a partial last pass. In `state --json`, `span_ticks` replaces `loops` and stores the arrangement duration at 960 ticks per beat.

## 4. Listen

Run `fast-forward -p song.ffp listen --from 0 --to 4 --json` on the passage you will change, before and after the edit. Drop `-p` for a live session. Pass the WAV to your audio tool if you have one; a path is not hearing. Follow the [listening guide](listening.md) for text-only replies and temporary WAV cleanup.

## 5. Check

Run `fast-forward -p song.ffp measure --json` for the mix. Measure each track, including audio tracks, with `fast-forward -p song.ffp measure --track t1 --json` using its ID. Read `silent`, `clipped_samples`, `peak_dbfs`, `lufs` and `limiter_reduction_db`. An intentionally empty track should be silent. If a track you expected to hear reports `silent: true`, investigate even if the mix isn't silent. Track measurements bypass the master and can hear muted tracks.

[Compare similar busy passages at matched loudness](sound-and-mix.md#check-a-mix-against-a-reference) against a suitable reference or the original mix. Check PLR for punch, bass mono loss for club playback, and whether the bass harmonics hold up in the small-speaker simulation.

Read the arrangement with `fast-forward -p song.ffp clip list` and inspect pitches and timing with `fast-forward -p song.ffp note list t1`. Run `fast-forward audio info draft.wav --json` to confirm the file is readable and compare its `seconds` with `bars × 4 × 60 / tempo` plus the render tail. In 4/4 at 124 BPM, four bars are about 7.74 seconds before the tail.

### What the checks do not prove

These checks tell you that the file exists, matches the planned length, isn't silent, doesn't clip and sits at a measured level. They cannot tell you whether the music is good. Report the numbers and ask the user to listen.

## 6. Revise

Make one change at a time, using IDs from `fast-forward -p song.ffp clip list --json` or `fast-forward -p song.ffp note list t1 --json`. For example, run `fast-forward -p song.ffp track volume t1 -3` to set the kit level to -3 dB. Listen again with the same bounds and scope.

See the [sound and mix reference](sound-and-mix.md) for adjusting sounds and levels. For other edits, use the [command reference](commands.md).

## 7. Export

Run `fast-forward -p song.ffp render final.wav --bits 24 --rate 44100 --json`. Check that `clipped_samples` is `0`. Run `fast-forward audio measure final.wav --json` on each actual export. Check `duration_s` against the arrangement plus decay, confirm zero clipped samples and report `lufs`, `peak_dbfs` and `true_peak_dbtp`. Listen from the start through the last decay for dropouts, abrupt transitions or a cut-off tail. For streaming and Bluetooth, aim for at most -1.0 dBTP. Even with the limiter on, conversion can change the peak.

If the export exceeds the true-peak target or the project's `limiter_reduction_db` shows heavy limiting, read `master.limiter_gain_db` from `fast-forward -p song.ffp mixer --json` and lower it. For example, if it's 6 dB, try `fast-forward -p song.ffp master limiter --gain-db 3`. If drive is already at 0 dB or the limiter is off, lower the master fader instead. Render again and measure the new export.

WAV is the only export format. Keep the `.ffp` beside the WAV so the user can edit the song later. In a live session without a project path, use `fast-forward save song.ffp` for the first save, then `fast-forward save` for later saves. If an [A/B comparison](session.md) is open, wait for the user's choice before saving.

## Worked example: First draft

Run this in a fresh folder. Save the two JSONL blocks below as `clips.jsonl` and `notes.jsonl`. In this new project's clip list, expect `c1` on `t1` for the kit, `c2` on `t3` for bass and `c3` on `t4` for chords. Check those IDs before continuing. The render adds a fixed half-second tail and uses the export format so you can verify it on the draft.

<!-- run: first-draft -->
```sh
fast-forward project new song.ffp
fast-forward -p song.ffp tempo set 124
fast-forward -p song.ffp track patch t1 factory:drums
fast-forward -p song.ffp track add Bass --patch factory:sub-bass
fast-forward -p song.ffp track add Chords --patch factory:pad
fast-forward -p song.ffp batch --json < clips.jsonl
fast-forward -p song.ffp clip list --json
fast-forward -p song.ffp batch --json < notes.jsonl
fast-forward -p song.ffp clip loop c1 4
fast-forward -p song.ffp clip loop c2 2
fast-forward -p song.ffp clip copy c3 8
fast-forward -p song.ffp render draft.wav --bits 24 --rate 44100 --tail 0.5 --json
fast-forward -p song.ffp measure --json
fast-forward audio info draft.wav --json
```

<!-- file: clips.jsonl -->
```jsonl
{"cmd":"clip add","args":{"track":"t1","start":0,"length":4}}
{"cmd":"clip add","args":{"track":"t3","start":0,"length":8}}
{"cmd":"clip add","args":{"track":"t4","start":0,"length":8}}
```

<!-- file: notes.jsonl -->
```jsonl
{"cmd":"note add","args":{"track":"t1","pitch":36,"start":0,"length":0.25,"vel":96}}
{"cmd":"note add","args":{"track":"t1","pitch":38,"start":1,"length":0.25,"vel":84}}
{"cmd":"note add","args":{"track":"t1","pitch":36,"start":2,"length":0.25,"vel":92}}
{"cmd":"note add","args":{"track":"t1","pitch":38,"start":3,"length":0.25,"vel":84}}
{"cmd":"note add","args":{"track":"t1","pitch":42,"start":0.5,"length":0.25,"vel":72}}
{"cmd":"note add","args":{"track":"t1","pitch":42,"start":1.5,"length":0.25,"vel":64}}
{"cmd":"note add","args":{"track":"t1","pitch":42,"start":2.5,"length":0.25,"vel":72}}
{"cmd":"note add","args":{"track":"t1","pitch":42,"start":3.5,"length":0.25,"vel":64}}
{"cmd":"note add","args":{"track":"t3","pitch":"C2","start":0,"length":1.5,"vel":88}}
{"cmd":"note add","args":{"track":"t3","pitch":"C2","start":2,"length":1.5,"vel":82}}
{"cmd":"note add","args":{"track":"t3","pitch":"Ab1","start":4,"length":1.5,"vel":88}}
{"cmd":"note add","args":{"track":"t3","pitch":"Ab1","start":6,"length":1.5,"vel":82}}
{"cmd":"note add","args":{"track":"t4","pitch":"C4","start":0,"length":4,"vel":68}}
{"cmd":"note add","args":{"track":"t4","pitch":"Eb4","start":0,"length":4,"vel":68}}
{"cmd":"note add","args":{"track":"t4","pitch":"G4","start":0,"length":4,"vel":68}}
{"cmd":"note add","args":{"track":"t4","pitch":"Ab3","start":4,"length":4,"vel":68}}
{"cmd":"note add","args":{"track":"t4","pitch":"C4","start":4,"length":4,"vel":68}}
{"cmd":"note add","args":{"track":"t4","pitch":"Eb4","start":4,"length":4,"vel":68}}
```
