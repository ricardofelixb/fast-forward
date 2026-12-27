# Mix with automation

Start with `fast-forward overview --json`. Read each section's `start`, `end`, `entering` and `leaving` before you set any points. Its `automation` lists lanes that move in the section on audible tracks, unmuted returns and the master; `track` holds the strip ID. Listen across each boundary and plan one move for what changes there: make room for a drop, hold a balance as parts enter, or leave a tail where a part stops. Skip changes that already work.

These settings are starting points for dance music in 4/4. Check by ear in the mix. Run each example in its own empty scratch folder and save the marked JSONL blocks under their given filenames.

## Filter sweep into a drop and out of a breakdown

Thin the last four to eight bars of a build if the drop needs more contrast. On a note track with a patch filter, find `filter1.cutoff` with `fast-forward automation targets t1 --json`. With a low-pass patch filter, bring down the cutoff for a darker breakdown, then open it as the arrangement comes back. For a `factory:bass` track with a build at beats 16 to 32, use `fast-forward automation set t1 filter1.cutoff 16 120` and `fast-forward automation set t1 filter1.cutoff 32 410` to open the filter back to its static cutoff. If the breakdown starts mid-song, add a point just before it to hold the earlier cutoff.

To pull out bass rather than darken the sound, add a `high_pass` EQ band. This works on any track, including an audio full-mix track. Start `i1.band1.frequency` between 20 and 40 Hz and sweep to a cutoff between 300 and 800 Hz. Put it back at 20 Hz on the drop's first beat. Use the insert and band IDs from your track. Below, the bass repeats while the kick enters at beat 32. Compare `low_db`, the low band's level relative to full-band RMS, in the first and last build bars and the drop bar. It should fall during the build and return on the drop.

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

## Keep a synth note ringing after its end

Use `hold` like a sustain pedal on a native synth note track. It's off before the first point. A `1` holds notes that end while the pedal is down; a `0` releases them using the patch's envelope. This doesn't change the stored notes or sustain notes played on the live keyboard. Add an off point wherever the phrase should release, even if it comes after the last note. If there is no off point, a render releases the held notes at the end of its range, before the tail. `automation enable t1 hold off` disables the lane without deleting its points.

Here the note ends at beat 1 but doesn't start releasing until beat 3. Measure beats 2 to 2.5 with the lane on and off to verify the sustain.

<!-- run: hold-a-synth-note -->
```sh
fast-forward project new song.ffp
fast-forward -p song.ffp tempo set 120
fast-forward -p song.ffp track patch t1 factory:lead
fast-forward -p song.ffp note add t1 C4 0 1
fast-forward -p song.ffp automation targets t1 --json
fast-forward -p song.ffp automation set t1 hold 0.5 1
fast-forward -p song.ffp automation set t1 hold 3 0
fast-forward -p song.ffp automation list t1 --target hold --at 0 --json
fast-forward -p song.ffp automation list t1 --target hold --at 2 --json
fast-forward -p song.ffp automation list t1 --target hold --at 3 --json
fast-forward -p song.ffp measure --track t1 --from 2 --to 2.5 --tail 0 --json
fast-forward -p song.ffp automation enable t1 hold off
fast-forward -p song.ffp measure --track t1 --from 2 --to 2.5 --tail 0.01 --json
```

## Reverb and delay throws before a change

Give the end of a vocal, lead or stab a tail into the next section without washing out the whole phrase. Add a reverb or delay return, make it fully wet and leave the track's send at its static base. For a return that's only for throws, leave the base at -60 dB. Hold `send.r1` there until the last beat or half beat, rise to -6 dB and go back to -60 dB on the downbeat. The input drops away while the return can still ring.

Here the lead ends just before the pad enters at beat 16. Use one return: `send.r1` on `t1` changes how much of the lead goes in; `delay1.feedback` on `r1` changes the repeats of that same delay from 35% to 55% for the throw, then back to 35%. Compare `rms_dbfs` from `measure --return r1` on the throw beat with the preceding beat and four-beat window. Listen past the downbeat to check that the repeats leave space for the new part.

<!-- file: throw-notes.jsonl -->
```jsonl
{"cmd":"note add","args":{"track":"t1","pitch":"E4","start":0,"length":15.5}}
{"cmd":"note add","args":{"track":"t3","pitch":"A3","start":16,"length":16}}
```

<!-- run: delay-throw -->
```sh
fast-forward project new song.ffp
fast-forward -p song.ffp tempo set 120
fast-forward -p song.ffp track patch t1 factory:lead
fast-forward -p song.ffp track add Pad --patch factory:pad
fast-forward -p song.ffp batch < throw-notes.jsonl
fast-forward -p song.ffp overview --json
fast-forward -p song.ffp return add Echo --effect delay
fast-forward -p song.ffp return effect set r1 delay1.time 0.125
fast-forward -p song.ffp return effect set r1 delay1.feedback 0.35
fast-forward -p song.ffp return effect set r1 delay1.mix 1
fast-forward -p song.ffp automation set t1 send.r1 15 -60
fast-forward -p song.ffp automation set t1 send.r1 15.5 -6
fast-forward -p song.ffp automation set t1 send.r1 16 -60
fast-forward -p song.ffp automation targets r1 --all --json
fast-forward -p song.ffp automation set r1 delay1.feedback 15 0.35
fast-forward -p song.ffp automation set r1 delay1.feedback 15.5 0.55
fast-forward -p song.ffp automation set r1 delay1.feedback 16 0.35
fast-forward -p song.ffp automation list r1 --target delay1.feedback --at 15.5 --json
fast-forward -p song.ffp measure --return r1 --from 11 --to 15 --tail 0 --json
fast-forward -p song.ffp measure --return r1 --from 14 --to 15 --tail 0 --json
fast-forward -p song.ffp measure --return r1 --from 15 --to 16 --tail 0 --json
```

For Outer Space 2, add the installed CLAP effect instead of the built-in delay. Find its descriptor with `fast-forward plugin list --kind effect --json`, then use `return effect add r1 clap --plugin ID` and read the effect instance ID in `mixer --json`. If that instance is `i1`, run `plugin param list i1 --find intensity --json` and `automation targets r1 --all --json`. Use the returned `i1.param:<id>` target instead of `delay1.feedback` in the same three points. If the descriptor uses `0–1` for `0–100%`, use `0.35`, `0.55`, `0.35`; otherwise use the values in that plugin's units. `plugin param get i1 ID --json` shows the plugin's formatted text. Keep the mix fully wet and keep the same return for the whole song.

## Ride the master without changing the stems

Use `volume` on `master` for a post-mix fade. Use `limiter.gain` to change drive into the enabled limiter; it does nothing when the limiter is off. Master effects use effect targets just like the return. This example opens the last section up, then restores the static master volume by disabling the lane without deleting points. `automation list --at` reports the stored curve's value even when the lane is `off`; playback then uses the base volume.

<!-- run: master-ride -->
```sh
fast-forward project new song.ffp
fast-forward -p song.ffp note add t1 C4 0 16
fast-forward -p song.ffp automation targets master --json
fast-forward -p song.ffp automation set master volume 0 -6
fast-forward -p song.ffp automation set master volume 16 0
fast-forward -p song.ffp automation move master volume 16 --to 12
fast-forward -p song.ffp automation list master --target volume --at 6 --json
fast-forward -p song.ffp automation enable master volume off
fast-forward -p song.ffp automation list master --target volume --at 12 --json
```

## Section-dependent ducking

When bass or pads sustain under a kick, put a compressor on the sustained track and use a kick-only track as its detector. The kick triggers the dip, so you don't need to draw a fader dip for every hit. The sustained track plays at its static level in the breakdown where the kick is absent. Set the attack and release so the kick gets through and the bass comes back before the next hit.

Here the bass repeats the same notes through the four-bar kick section and the four-bar breakdown. Subtract `rms_dbfs` from `peak_dbfs` in each `measure --track t3` reply. The bass should have lower RMS and a wider gap from peak to RMS with the kick playing. Listen to the recovery between hits. If you need a deeper dip for the whole kick section, add a separate `volume` ride. Hold -1 dB from beat 0 to 15.5 and restore the 0 dB base at beat 16. Check the compressor on its own first.

<!-- file: duck-notes.jsonl -->
```jsonl
{"cmd":"note add","args":{"track":"t1","pitch":"G1","start":0,"length":0.25,"vel":127}}
{"cmd":"note add","args":{"track":"t1","pitch":"G1","start":1,"length":0.25,"vel":127}}
{"cmd":"note add","args":{"track":"t1","pitch":"G1","start":2,"length":0.25,"vel":127}}
{"cmd":"note add","args":{"track":"t1","pitch":"G1","start":3,"length":0.25,"vel":127}}
{"cmd":"note add","args":{"track":"t3","pitch":"G2","start":0,"length":3.75}}
```

<!-- run: section-ducking -->
```sh
fast-forward project new song.ffp
fast-forward -p song.ffp track patch t1 factory:kick
fast-forward -p song.ffp track add Bass --patch factory:sub-bass
fast-forward -p song.ffp clip add t1 0 4
fast-forward -p song.ffp clip add t3 0 4
fast-forward -p song.ffp batch < duck-notes.jsonl
fast-forward -p song.ffp clip loop c1 4
fast-forward -p song.ffp clip loop c2 8
fast-forward -p song.ffp overview --json
fast-forward -p song.ffp track insert add t3 compressor
fast-forward -p song.ffp track insert compressor t3 i1 --detector t1 --attack-ms 3 --release-ms 120 --ratio 4 --threshold-db -30
fast-forward -p song.ffp measure --track t3 --from 0 --to 16 --tail 0 --json
fast-forward -p song.ffp measure --track t3 --from 16 --to 32 --tail 0 --json
```

## Before keeping a move

- Set static levels and EQ before you automate.
- Prefer a send when a section needs more space and EQ when a part crowds a frequency range. Don't reach for volume first.
- Keep each lane's base at its static mix value. For example, `fast-forward automation enable t1 volume off` restores the static fader without deleting points.
- Check each move with the meter named above, then listen across the section change.
