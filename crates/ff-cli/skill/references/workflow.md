# From brief to export

## 1. Brief

Before running any command, turn the request into a short written plan: tempo in BPM, musical key, length in bars, sections, and each track's role. Infer what you can and state your assumptions. Ask only if a wrong guess would waste the draft.

For the example below: assume C minor, 124 BPM and four bars in 4/4. Make one four-bar section with a kit for the beat, a bass for the low end, and a pad for chords. Leave the audio track empty.

## 2. Project

Run `ff status --json` before editing. If the song is already open, work in its session and leave off `-p`. For a new song on disk, use `ff project new song.ffp`. It starts with note track `t1` and audio track `t2`.

Set the tempo with `ff -p song.ffp tempo set 124`. Assign a factory kit such as `factory:rack-studio` with `ff -p song.ffp track patch t1 factory:rack-studio`. Use `ff -p song.ffp track add Bass --patch factory:sub-bass` to add a note track with a sound. Discover factory kits with `ff -p song.ffp patch list --kind kit --origin factory --json`.

## 3. Draft

Write one JSON object per line, with a `cmd` string and an `args` object. Feed the JSONL file to `ff -p song.ffp batch` on stdin, as in the example below. Either every edit applies or none does. In a live session the whole batch is one undo step.

The JSON batch reply is only `{"applied":N}`. Create clips first, then read `id` and `track` from `ff -p song.ffp clip list --json` before writing the notes batch. `note add` takes a track ID and a start in song beats, so put each note inside its intended clip. Use the returned clip IDs to repeat material with `ff -p song.ffp clip loop c1 4` or place an independent copy with `ff -p song.ffp clip copy c3 8`. Don't write the same notes twice.

## 4. Listen

Run `ff -p song.ffp render draft.wav` and give the user the path to `draft.wav` for their player. An unchanged project rendered with the same settings gives the same samples.

In a live session with audio enabled, use `ff seek 0`, then `ff play`. To audition a section on repeat, set its beat range with `ff loop set 0 16` and enable it with `ff loop on`. Use `ff stop` to stop playback.

## 5. Check

Run `ff -p song.ffp measure --json` for the mix. Measure each track, including audio tracks, with `ff -p song.ffp measure --track t1 --json` using its ID. Read `silent`, `clipped_samples`, `peak_dbfs`, `lufs` and `limiter_reduction_db`. An intentionally empty track should be silent. If a track you expected to hear reports `silent: true`, investigate even if the mix isn't silent. Track measurements bypass the master and can hear muted tracks.

Read the arrangement with `ff -p song.ffp clip list` and inspect pitches and timing with `ff -p song.ffp note list t1`. Run `ff audio info draft.wav --json` to confirm the file is readable and compare its `seconds` with `bars × 4 × 60 / tempo` plus the render tail. In 4/4 at 124 BPM, four bars are about 7.74 seconds before the tail.

### What the checks do not prove

These checks tell you that the file exists, matches the planned length, isn't silent, doesn't clip and sits at a measured level. They cannot tell you whether the music is good. Report the numbers and ask the user to listen.

## 6. Revise

Make one change at a time, using IDs from `ff -p song.ffp clip list --json` or `ff -p song.ffp note list t1 --json`. For example, run `ff -p song.ffp track volume t1 -3` to set the kit level to -3 dB. Measure and render again after the change so the user can compare.

See the targeted edits reference for changing specific parts and the sound and mix reference for adjusting sounds and levels. Until those are bundled, use the [command reference](commands.md).

## 7. Export

Run `ff -p song.ffp render final.wav --bits 24 --rate 44100 --json`. The reply's `clipped_samples` must be `0` and `peak_dbfs` must be at or below the limiter ceiling, which defaults to -1 dBFS. If `limiter_reduction_db` in the mix measurement shows the limiter working hard, read `master.volume_db` from `ff -p song.ffp mixer --json`. The master volume command sets an absolute value. Choose a lower value than the current one: if it's -6 dB, try `ff -p song.ffp master volume -9`. Then measure and render again.

WAV is the only export format. Keep the `.ffp` beside the WAV so the user can edit the song later. In a live session without a project path, use `ff save song.ffp` for the first save, then `ff save` for later saves.

## Worked example: First draft

Run this in a fresh folder. Save the two JSONL blocks below as `clips.jsonl` and `notes.jsonl`. In this new project's clip list, expect `c1` on `t1` for the kit, `c2` on `t3` for bass and `c3` on `t4` for chords. Check those IDs before continuing. The render adds a fixed half-second tail and uses the export format so you can verify it on the draft.

<!-- run: first-draft -->
```sh
ff project new song.ffp
ff -p song.ffp tempo set 124
ff -p song.ffp track patch t1 factory:rack-studio
ff -p song.ffp track add Bass --patch factory:sub-bass
ff -p song.ffp track add Chords --patch factory:warm-pad
ff -p song.ffp batch --json < clips.jsonl
ff -p song.ffp clip list --json
ff -p song.ffp batch --json < notes.jsonl
ff -p song.ffp clip loop c1 4
ff -p song.ffp clip loop c2 2
ff -p song.ffp clip copy c3 8
ff -p song.ffp render draft.wav --bits 24 --rate 44100 --tail 0.5 --json
ff -p song.ffp measure --json
ff audio info draft.wav --json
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
