# Mixing

Balance before making the song louder. Measure and listen to the same busy section before and after each edit. Commands use the live session unless you add `-p song.ffp` for a project on disk.

## Original instrumentals for singers
Don't generate or record a vocal. Stereo EQ alone isn't a finished project. Without an audio tool, [report measurements only](listening.md) and ask the user to judge the sound.

1. **Before importing**, save the `.ffp` in a new `~/Music/Fast Forward/<song>/` folder. In shell commands use `"$HOME/Music/Fast Forward/$song"`. Keep all referenced audio files in its `audio/` subfolder. Never overwrite existing work.
2. **Get the parts.** Use supplied multitracks or true stems. With stereo alone, run [local Demucs](stems.md) with `htdemucs_ft`. Ask before the first download. If you lack permission, hit a blocker or can't get usable stems, report the project as incomplete and explain why.
3. **Import and align** separate labelled tracks for drums, bass and the remaining music. Keep any music in `vocals.wav`. Keep the untouched original on a muted track. If only multitracks were supplied, use their raw sum as the original. After separation, compare the stem sum with the original at matched loudness, never both together. Check for bleed, missing notes and smeared attacks.
4. **Balance each track.** List the files in `~/Music/References` before mixing. Use the user's chosen reference first. Balance each track with its own fader. Can you follow the bass under the kick? Do the drums still punch? [Ride down](mix-automation.md) leads or reverb that crowd the future vocal. A/B the stem mix against the original at matched loudness in dense passages and across the full song. Fix any separation losses. [Compare similar busy passages](sound-and-mix.md#check-a-mix-against-a-reference) at equal loudness with a suitable reference if available.
5. **Leave headroom.** Check the loudest peaks with the limiter off. Leave several dB free in the editable mix for the future vocal. If a louder master is wanted, make it separately. Compare at equal loudness and back off if it flattens the dynamics or section contrast.
6. **Save and verify.** Reopen the `.ffp`. Check `track list --json` and `clip list --json`: the original is muted, each stem is active and all files load. In a scratch copy, mute each part in turn to confirm it contributes to the mix. Place the WAV and an externally encoded MP3 beside the `.ffp`. [Measure both and listen through the last decay](workflow.md#7-export). Fix any clipping or missing tail and recheck. At delivery, name the reference you compared and the passages you checked, or explain why you used the original alone.

## Pick the meter
| What you are comparing | What to read |
|---|---|
| Drums and other short hits | `peak_dbfs`. For a kit pad, run `fast-forward measure --track t1 --pad Clap --json`. Use the pad's label or trigger note and a range where it plays. |
| Sustained parts such as bass, leads and pads | `rms_dbfs` from `fast-forward measure --track t3 --json`. Use matching representative phrases; silent beats lower RMS. |
| Loudness and punch of the mix | Compare `lufs` and `plr_db` over matching drops. PLR is true peak minus integrated loudness; less PLR can mean that limiting has dulled the hits. Don't balance a kick against a clap by LUFS: K-weighting discounts a kick near 44 Hz and favours brighter sounds. |
| Tone | Use `low_db`, `low_mid_db`, `mid_db` and `high_db` to see where the energy sits. `centroid_hz` is a brightness check, not a target on its own. |

Pad and track measurements are post-fader and bypass the master. Pad measurements exclude the other pads. Use `--from 0 --to 16 --tail 0` for an exact 16-beat window without a release tail.

**Optional tech house example, not a fallback or target.** Full 16-second grooves from four released tracks measured `lufs` -10.7 to -10.3 LUFS. Band levels in dB relative to full-band RMS: `low_db` -2.1 to -1.3 (below 100 Hz), `low_mid_db` -7.1 to -6.2 (100–500 Hz), `mid_db` -16.7 to -9.3 (500–4000 Hz), `high_db` -18.2 to -12.4 (above 4000 Hz).

## Set levels at the source
1. Set `fast-forward master volume 0` and `fast-forward master limiter off` while balancing. Start with the kick alone around **-9 dBFS peak**. In an existing mix, measure the kick pad first, then check the sum.
2. Change the gain of a copied patch with `fast-forward block set mix-kick amp1.gain 1.875`. Amp gain is a multiplier capped at 2.0. If that isn't enough, try another sound or lower competing parts.
3. Set accents with `fast-forward note set n5 --vel 122`. Halving velocity cuts about 6 dB. Scale velocities together or change patch gain to preserve accents. Trim whole tracks with their faders, not individual pads. Keep track and master faders at 0 dB or below.

## Balance by role
Bring in kick, bass, backbeat, lead, chords, percussion, then effects. Use these numbers as starting points for a kick-led mix, not targets.
| Role | Meter | Starting point |
|---|---|---|
| Kick | Peak | About -9 dBFS alone |
| Bass | RMS, then peak check | RMS close to kick RMS; peak 2–4 dB below kick peak |
| Clap or snare | Peak | 3–5 dB below kick |
| Rim or percussion | Peak | 8–12 dB below kick |
| Open hat | Peak | 10–14 dB below kick |
| Closed hat | Peak | 14–18 dB below kick |
| Shaker | Peak | 18–22 dB below kick |
| Lead or hook | RMS | 3–6 dB below bass RMS |
| Chords, stabs or pads | RMS | 6–10 dB below bass RMS; use peak to check a short stab |
| Effects or risers | RMS | At least 12 dB below bass RMS; check peaks on short effects |

Listen quietly. Check that the kick and bass lead, the clap lands clearly and the hats don't jump out. About -6 dBFS peak with the limiter off is a headroom check, not a target.

## Low end
- Give each low range one owner. Let the kick have the lowest thump and put the bass above or between kicks. Try the bass root on the kick pitch or an octave away. Keep both centred.
- If the bass sustains under the kick, aim for 3 to 6 dB of ducking on each hit. At 124 BPM try `fast-forward track insert compressor t3 i1 --detector t1 --attack-ms 3 --release-ms 100 --ratio 4 --threshold-db -18`. Use the actual bass compressor and kick-only track IDs. A kit detector hears every pad. Adjust the threshold for your kick level and listen for the bass to recover.
- When you add a part to a full mix or two parts crowd the bottom, run `clash` over beats where both play. Cut the part that should give way using its eight-band EQ, then rerun `clash` over the same beats. If the part doesn't need the lows in or below that range, set a `high_pass` at `high_hz` with `--slope 24` for 24 dB/octave. Look for lower `overlap` in the affected bands. It may drop only modestly. If the part needs its lows elsewhere, use a `peak` cut of 3 to 6 dB at `centre_hz` with the reported `q`. Check that its level in that range, `a_db` for the first part or `b_db` for the second, falls by about the cut depth. Look for `louder` to shift toward the part that should win. `overlap` can stay the same after a peak cut. Leave the track and master volumes where you balanced them.
  The range's `louder` tells you which part is winning: `a` is the first, `b` the second, and `even` means they're within 3 dB.

## Tone, space and pan
- Fix level before EQ. If two parts sound harsh or muddy together, use `clash` to find the shared range. Cut before boosting and start with moves of 3 dB or less when shaping tone. Compare band levels and centroid on the same beats.
- Put reverb and delay on returns. Try `fast-forward return add Space`, `fast-forward return effect add r1 reverb` and `fast-forward send set t4 r1 -18`, using your IDs. Raise the send until you just hear it. Keep kick and bass dry.
- Start with the clap and lead in the centre. Pan supporting parts 0.2 to 0.5 off centre without letting one side dominate. Kit pads share pan and EQ. Copy a pad's patch to change its tone or put it on a separate track for independent pan, EQ or detection.
- See the [mix automation guide](mix-automation.md) for tone, space or level changes at section boundaries.

## Worked example: four bars of drums and bass

Work in an empty scratch folder. Save the two JSONL blocks as `groove.jsonl` and `levels.jsonl`. The first places one bar of notes; the clips repeat it four times. The second pulls down the hats, shaker and rim and raises the clap by velocity. The copied kick, clap and bass patches set the gain for each sound without raising a track fader. The bass plays G1 between kicks, so it doesn't need a sidechain.

<!-- file: groove.jsonl -->
```jsonl
{"cmd":"note add","args":{"track":"t1","pitch":36,"start":0,"length":0.25}}
{"cmd":"note add","args":{"track":"t1","pitch":36,"start":1,"length":0.25}}
{"cmd":"note add","args":{"track":"t1","pitch":36,"start":2,"length":0.25}}
{"cmd":"note add","args":{"track":"t1","pitch":36,"start":3,"length":0.25}}
{"cmd":"note add","args":{"track":"t1","pitch":39,"start":1,"length":0.25}}
{"cmd":"note add","args":{"track":"t1","pitch":39,"start":3,"length":0.25}}
{"cmd":"note add","args":{"track":"t1","pitch":46,"start":0.5,"length":0.25}}
{"cmd":"note add","args":{"track":"t1","pitch":46,"start":2.5,"length":0.25}}
{"cmd":"note add","args":{"track":"t1","pitch":42,"start":1.5,"length":0.25}}
{"cmd":"note add","args":{"track":"t1","pitch":42,"start":3.5,"length":0.25}}
{"cmd":"note add","args":{"track":"t1","pitch":38,"start":0.75,"length":0.15}}
{"cmd":"note add","args":{"track":"t1","pitch":38,"start":1.75,"length":0.15}}
{"cmd":"note add","args":{"track":"t1","pitch":38,"start":2.75,"length":0.15}}
{"cmd":"note add","args":{"track":"t1","pitch":38,"start":3.75,"length":0.15}}
{"cmd":"note add","args":{"track":"t1","pitch":37,"start":1.75,"length":0.2}}
{"cmd":"note add","args":{"track":"t1","pitch":37,"start":3.75,"length":0.2}}
{"cmd":"note add","args":{"track":"t3","pitch":"G1","start":0.5,"length":0.36}}
{"cmd":"note add","args":{"track":"t3","pitch":"G1","start":1.5,"length":0.36}}
{"cmd":"note add","args":{"track":"t3","pitch":"G1","start":2.5,"length":0.36}}
{"cmd":"note add","args":{"track":"t3","pitch":"G1","start":3.5,"length":0.36}}
```

<!-- file: levels.jsonl -->
```jsonl
{"cmd":"note set","args":{"note":"n5","vel":122}}
{"cmd":"note set","args":{"note":"n6","vel":122}}
{"cmd":"note set","args":{"note":"n7","vel":48}}
{"cmd":"note set","args":{"note":"n8","vel":48}}
{"cmd":"note set","args":{"note":"n9","vel":29}}
{"cmd":"note set","args":{"note":"n10","vel":29}}
{"cmd":"note set","args":{"note":"n11","vel":19}}
{"cmd":"note set","args":{"note":"n12","vel":19}}
{"cmd":"note set","args":{"note":"n13","vel":19}}
{"cmd":"note set","args":{"note":"n14","vel":19}}
{"cmd":"note set","args":{"note":"n15","vel":64}}
{"cmd":"note set","args":{"note":"n16","vel":64}}
```

<!-- run: drums-and-bass -->
```sh
fast-forward project new song.ffp
fast-forward -p song.ffp tempo set 124
fast-forward -p song.ffp master volume 0
fast-forward -p song.ffp master limiter off
fast-forward -p song.ffp kit new groove --from factory:drums
fast-forward -p song.ffp patch new shaker --from factory:closed-hat
fast-forward -p song.ffp block set shaker filter1.cutoff 8000
fast-forward -p song.ffp block set shaker env1.decay 0.07
fast-forward -p song.ffp kit pad set groove 38 shaker --label Shaker
fast-forward -p song.ffp track patch t1 groove
fast-forward -p song.ffp track add Bass --patch factory:bass
fast-forward -p song.ffp clip add t1 0 4
fast-forward -p song.ffp clip add t3 0 4
fast-forward -p song.ffp clip loop c1 4
fast-forward -p song.ffp clip loop c2 4
fast-forward -p song.ffp batch < groove.jsonl
fast-forward -p song.ffp measure --track t1 --pad Kick --from 0 --to 4 --tail 0 --json
fast-forward -p song.ffp measure --track t1 --pad Clap --from 0 --to 4 --tail 0 --json
fast-forward -p song.ffp measure --track t1 --pad 'Open Hat' --from 0 --to 4 --tail 0 --json
fast-forward -p song.ffp measure --track t1 --pad 'Closed Hat' --from 0 --to 4 --tail 0 --json
fast-forward -p song.ffp measure --track t1 --pad Shaker --from 0 --to 4 --tail 0 --json
fast-forward -p song.ffp measure --track t1 --pad Rim --from 0 --to 4 --tail 0 --json
fast-forward -p song.ffp patch new mix-kick --from factory:kick
fast-forward -p song.ffp block set mix-kick amp1.gain 1.875
fast-forward -p song.ffp kit pad set groove 36 mix-kick --pitch 31 --label Kick
fast-forward -p song.ffp patch new mix-clap --from factory:clap
fast-forward -p song.ffp block set mix-clap amp1.gain 2
fast-forward -p song.ffp block set mix-clap delay1.mix 0
fast-forward -p song.ffp kit pad set groove 39 mix-clap --label Clap
fast-forward -p song.ffp patch new bass-harmonics --from factory:bass
fast-forward -p song.ffp track patch t3 bass-harmonics
fast-forward -p song.ffp block set bass-harmonics amp1.gain 0.85
fast-forward -p song.ffp block set bass-harmonics env1.sustain 0.7
fast-forward -p song.ffp block set bass-harmonics env1.decay 0.08
fast-forward -p song.ffp block set bass-harmonics filter1.cutoff 600
fast-forward -p song.ffp batch < levels.jsonl
fast-forward -p song.ffp measure --track t1 --pad Kick --from 0 --to 16 --tail 0 --json
fast-forward -p song.ffp measure --track t1 --pad Clap --from 0 --to 16 --tail 0 --json
fast-forward -p song.ffp measure --track t1 --pad 'Open Hat' --from 0 --to 16 --tail 0 --json
fast-forward -p song.ffp measure --track t1 --pad 'Closed Hat' --from 0 --to 16 --tail 0 --json
fast-forward -p song.ffp measure --track t1 --pad Shaker --from 0 --to 16 --tail 0 --json
fast-forward -p song.ffp measure --track t1 --pad Rim --from 0 --to 16 --tail 0 --json
fast-forward -p song.ffp measure --track t3 --from 0 --to 16 --tail 0 --json
fast-forward -p song.ffp master limiter on --gain-db 9
fast-forward -p song.ffp measure --from 0 --to 16 --tail 0 --json
```

The kick peaks near -9 dBFS and the clap near -13. The bass RMS is within 1 dB of the kick RMS. The final loop measures about -12.4 LUFS with roughly 3.6 dB of limiting. Don't drive it harder just to match a reference.

## Worked example: carve a full mix around a bass
To remove or replace the original bass instead of EQing the mix, see [Split audio into stems](stems.md). To try carving with EQ, save the notes below as `carve-groove.jsonl` in a fresh scratch folder. Loop and render four passes, import the WAV as `t3` in a new song, then add `t4` with `factory:sub-bass` on the same beats. New projects already have empty tracks `t1` and `t2`.
<!-- file: carve-groove.jsonl -->
```jsonl
{"cmd":"note add","args":{"track":"t1","pitch":36,"start":0,"length":0.25}}
{"cmd":"note add","args":{"track":"t1","pitch":39,"start":1,"length":0.25}}
{"cmd":"note add","args":{"track":"t1","pitch":36,"start":2,"length":0.25}}
{"cmd":"note add","args":{"track":"t1","pitch":39,"start":3,"length":0.25}}
{"cmd":"note add","args":{"track":"t3","pitch":"C#2","start":0,"length":1.25}}
{"cmd":"note add","args":{"track":"t3","pitch":"A2","start":1.25,"length":1.25}}
{"cmd":"note add","args":{"track":"t3","pitch":"B3","start":2.5,"length":1.5}}
```
Read `ranges` before choosing EQ settings. Here the low range ends near 140 Hz, so the 120 Hz high-pass is within one third-octave band of `high_hz`. Add the 250 Hz peak cut only if `ranges` also names a low-mid clash, as it does here. This example uses `q` of 1.4 for a broader cut than the report suggests. Compare `clash` overlap in the high-passed lows. Near 250 Hz, look for `a_db` to fall by about 3 dB and `louder` to shift to `b`. Use `spectrum --track t3` to check where the cuts landed. Check `mixer` for unchanged volume and `measure` for zero clipped samples.
<!-- run: carve-low-end -->
```sh
fast-forward project new groove.ffp
fast-forward -p groove.ffp track patch t1 factory:drums
fast-forward -p groove.ffp track add Bass --patch factory:bass
fast-forward -p groove.ffp batch < carve-groove.jsonl
fast-forward -p groove.ffp clip loop c1 4
fast-forward -p groove.ffp clip loop c2 4
fast-forward -p groove.ffp render groove.wav --to 16 --tail 0
fast-forward project new song.ffp
fast-forward -p song.ffp audio import groove.wav --start 0
fast-forward -p song.ffp track add Sub --patch factory:sub-bass
fast-forward -p song.ffp note add t4 C#3 0 1.25
fast-forward -p song.ffp note add t4 A3 1.25 1.25
fast-forward -p song.ffp note add t4 B4 2.5 1.5
fast-forward -p song.ffp clip loop c2 4
fast-forward -p song.ffp clash t3 t4 --to 16 --json
fast-forward -p song.ffp spectrum --track t3 --to 16 --json
fast-forward -p song.ffp spectrum --track t4 --to 16 --json
fast-forward -p song.ffp measure --to 16 --tail 0 --json
fast-forward -p song.ffp track insert add t3 eq
fast-forward -p song.ffp track insert eq t3 i1 1 --shape high_pass --frequency-hz 120 --slope 24
fast-forward -p song.ffp track insert eq t3 i1 3 --shape peak --frequency-hz 250 --gain-db -3 --q 1.4
fast-forward -p song.ffp clash t3 t4 --from 0 --to 16 --json
fast-forward -p song.ffp spectrum --track t3 --from 0 --to 16 --json
fast-forward -p song.ffp spectrum --track t4 --from 0 --to 16 --json
fast-forward -p song.ffp measure --from 0 --to 16 --tail 0 --json
fast-forward -p song.ffp mixer --json
```

## Set final loudness
For a louder delivery copy, leave the master at 0 dB. Start with `fast-forward master limiter on --gain-db 0` and raise input gain a little at a time. Measure the same section and check `lufs`, `plr_db`, `true_peak_dbtp` and `clipped_samples`. The master limiter enforces a -1.0 dBTP true-peak ceiling. Check `true_peak_dbtp` on the exported file too, since resampling or bit-depth conversion can change the peak. If `limiter_reduction_db` goes below -4 dB or PLR falls and the kick loses its attack, back off the drive. Leave the mix quieter than the references if making it louder hurts the balance or punch.
