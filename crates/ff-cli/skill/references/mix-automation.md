# Mix with automation

Start with `fast-forward overview --json`. Read each section's `start`, `end`, `entering` and `leaving` before you set any points. Listen across each boundary and plan one move for what changes there: make room for a drop, hold a balance as parts enter, or leave a tail where a part stops. Skip changes that already work.

These settings are starting points for dance music in 4/4. Check by ear in the mix. Run each example in its own empty scratch folder and save the marked JSONL blocks under their given filenames.

## Filter sweep into a drop and out of a breakdown

Thin the last four to eight bars of a build if the drop needs more contrast. On a note track with a patch filter, find `filter1.cutoff` with `fast-forward automation targets t1 --json`. With a low-pass patch filter, bring down the cutoff for a darker breakdown, then open it as the arrangement comes back. Set the cutoff back to its static setting where the sweep ends.

To pull out bass rather than darken the sound, add a `high_pass` EQ band. This works on any track, including an audio full-mix track. Sweep `i1.band1.frequency` from 20 to 40 Hz up to 300 to 800 Hz, then put it back at 20 Hz on the drop's first beat. Use the insert and band IDs from your track. Below, the bass repeats while the kick enters at beat 32. Compare `low_db`, the low band's level relative to full-band RMS, in the first and last build bars and the drop bar. It should fall during the build and return on the drop.

<!-- file: sweep-notes.jsonl -->
```jsonl
{"cmd":"note add","args":{"track":"t1","pitch":"A1","start":0,"length":1}}
{"cmd":"note add","args":{"track":"t1","pitch":"A1","start":1,"length":1}}
{"cmd":"note add","args":{"track":"t1","pitch":"A1","start":2,"length":1}}
{"cmd":"note add","args":{"track":"t1","pitch":"A1","start":3,"length":1}}
{"cmd":"note add","args":{"track":"t3","pitch":"G1","start":32,"length":0.25}}
{"cmd":"note add","args":{"track":"t3","pitch":"G1","start":33,"length":0.25}}
{"cmd":"note add","args":{"track":"t3","pitch":"G1","start":34,"length":0.25}}
{"cmd":"note add","args":{"track":"t3","pitch":"G1","start":35,"length":0.25}}
```

<!-- run: sweep-into-drop -->
```sh
fast-forward project new song.ffp
fast-forward -p song.ffp track patch t1 factory:bass
fast-forward -p song.ffp track add Kick --patch factory:kick
fast-forward -p song.ffp clip add t1 0 4
fast-forward -p song.ffp clip add t3 32 4
fast-forward -p song.ffp batch < sweep-notes.jsonl
fast-forward -p song.ffp clip loop c1 10
fast-forward -p song.ffp clip loop c2 2
fast-forward -p song.ffp overview --json
fast-forward -p song.ffp track insert add t1 eq
fast-forward -p song.ffp track insert eq t1 i1 1 --shape high_pass --frequency-hz 20 --slope 48
fast-forward -p song.ffp automation set t1 i1.band1.frequency 0 20
fast-forward -p song.ffp automation set t1 i1.band1.frequency 31.99 800
fast-forward -p song.ffp automation set t1 i1.band1.frequency 32 20
fast-forward -p song.ffp measure --track t1 --from 0 --to 4 --tail 0 --json
fast-forward -p song.ffp measure --track t1 --from 28 --to 32 --tail 0 --json
fast-forward -p song.ffp measure --track t1 --from 32 --to 36 --tail 0 --json
```

## Volume rides by section density

Where `overview` shows more tracks entering, ride sustained parts like pads or chords down 1 to 3 dB at the section boundary. Bring them back up when the section thins. In sparse sections, try riding the lead or full mix up 1 dB instead of turning others down. Set a point just before each boundary so the lane doesn't drift across the whole previous section.

Here the pad and lead play for all 12 bars. A counter-melody enters on beat 16 and leaves on beat 32. Give it room by pulling the pad down 3 dB in the middle, and lift the lead 1 dB in the outer sections. Compare each section's `mix.rms_dbfs` in the two overview replies. The difference between the loudest and quietest sections should shrink without making their contrast disappear.

<!-- file: ride-notes.jsonl -->
```jsonl
{"cmd":"note add","args":{"track":"t1","pitch":"C2","start":0,"length":48}}
{"cmd":"note add","args":{"track":"t1","pitch":"G3","start":0,"length":48}}
{"cmd":"note add","args":{"track":"t3","pitch":"E4","start":0,"length":48}}
{"cmd":"note add","args":{"track":"t4","pitch":"G4","start":16,"length":15.5}}
```

<!-- run: ride-by-density -->
```sh
fast-forward project new song.ffp
fast-forward -p song.ffp track patch t1 factory:pad
fast-forward -p song.ffp track add Lead --patch factory:lead
fast-forward -p song.ffp track add Counter --patch factory:lead
fast-forward -p song.ffp track volume t3 -3
fast-forward -p song.ffp batch < ride-notes.jsonl
fast-forward -p song.ffp overview --to 48 --json
fast-forward -p song.ffp automation set t1 volume 15.5 0
fast-forward -p song.ffp automation set t1 volume 16 -3
fast-forward -p song.ffp automation set t1 volume 31.5 -3
fast-forward -p song.ffp automation set t1 volume 32 0
fast-forward -p song.ffp automation set t3 volume 15.5 -2
fast-forward -p song.ffp automation set t3 volume 16 -3
fast-forward -p song.ffp automation set t3 volume 31.5 -3
fast-forward -p song.ffp automation set t3 volume 32 -2
fast-forward -p song.ffp overview --from 0 --to 48 --json
```
