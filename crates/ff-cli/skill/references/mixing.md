# Mixing

Balance the song before making it louder. Pick a section where the main parts play together. Measure the same beats after each edit, then listen to those beats in the mix. These commands use the live session unless you add `-p song.ffp` for a project on disk.

## Pick the meter

| What you are comparing | What to read |
|---|---|
| Drums and other short hits | `peak_dbfs`. For a kit pad, run `fast-forward measure --track t1 --pad Clap --json`. Use the pad's label or trigger note and a range where it plays. |
| Sustained parts such as bass, leads and pads | `rms_dbfs` from `fast-forward measure --track t3 --json`. Use matching representative phrases; silent beats lower RMS. |
| Loudness of the whole mix | `lufs` from `fast-forward measure --json`. Don't balance a kick against a clap by LUFS. K-weighting discounts a kick near 44 Hz by several dB and favours brighter sounds. A LUFS match can leave the clap too loud in the mix. |
| Tone | Use `low_db`, `low_mid_db`, `mid_db` and `high_db` to see where the energy sits. `centroid_hz` is a brightness check, not a target on its own. |

Pad and track measurements are post-fader and bypass the master. Pad measurements exclude the other pads. Use `--from 0 --to 16 --tail 0` for an exact 16-beat window without a release tail.

## Set levels at the source

1. Set `fast-forward master volume 0` and `fast-forward master limiter off` while balancing. Use the whole-mix meter with only the kick playing to start it around **-9 dBFS peak**. If the rest of the song is already in place, start by measuring the pad alone and then check the sum. Starting the kick at -6 dBFS left a tested mix peaking at -3.5 dBFS before limiting.
2. Use the patch's amp gain for the sound as a whole. Copy a factory patch before editing it, and assign the copy only where you need it. For example, `fast-forward block set mix-kick amp1.gain 1.875`. Amp gain is a multiplier, not dB, and tops out at 2.0. If that isn't enough, try a different sound or turn the competing parts down.
3. Use note velocity for hit level and accents: `fast-forward note set n5 --vel 122`. Velocity scales amplitude linearly, so halving it cuts about 6 dB. To move a part without flattening its accents, scale the velocities together or change its patch gain.
4. Keep track faders and the master fader at 0 dB or below. Trim a whole track with its fader if needed, but set individual pad levels in the patches or notes. Leave enough room for the parts to sum without clipping.

## Balance by role

Bring in kick, bass, clap or snare, hook or lead, chords, hats and percussion, then effects. Skip roles the song doesn't have. Start here for a kick-led mix and change the balance for the song, not to hit every number.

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

Listen quietly with all the parts playing. Make sure the kick and bass still lead, the clap lands clearly and the hats don't jump out. Recheck the full mix with the limiter off. Around -6 dBFS peak is a useful headroom check, not a level to force.

## Low end

- Give each low range one owner. Let the kick have the lowest thump and give the bass room above or between kicks. For a pitched kick, try the bass root on the kick pitch or an octave away. Keep both centred.
- Sidechain only if the bass sustains under the kick. Short offbeat notes often leave enough room already. Start with 1–5 ms attack and 80–150 ms release at 124 BPM. Aim for 3–6 dB of ducking on the hit and listen for the bass to recover in time.
- For a bass compressor on `t3` with a kick-only track `t1`, try `fast-forward track insert compressor t3 i1 --detector t1 --attack-ms 3 --release-ms 100 --ratio 4 --threshold-db -18`. Use the bass compressor's actual insert ID and adjust the threshold for your kick level. A detector keyed from a kit track hears every pad, not just the kick.
- If other tracks crowd the bottom, cut what they don't need. The track EQ has `low_shelf`, `peak` and `high_shelf`, not a high-pass. On a track with EQ, try `fast-forward track insert eq t4 i1 1 --shape low_shelf --frequency-hz 200 --gain-db -12`, using the actual track and insert IDs. For a separate hat or shaker track, try a shelf around 300–500 Hz. Leave a sound alone if it isn't getting in the way.

## Tone, space and pan

- Fix level before EQ. Cut before boosting and start with moves of 3 dB or less when shaping tone. Try 200–400 Hz for muddy chords or 2–5 kHz for a harsh clap or lead. Compare band levels and centroid on the same beats to see what changed. If the mix is too bright, turn the hats down before cutting the whole top end.
- Use reverb and delay on returns. Start with `fast-forward return add Space`, `fast-forward return effect add r1 reverb` and `fast-forward send set t4 r1 -18`, using the returned ID and the track you want to send. Raise the send from -18 dB until you just hear it. Keep kick and bass dry. Leave drums mostly dry; try a short room if the backbeat needs depth.
- Keep the kick and bass centred. Start with the clap and main lead in the centre too. Spread supporting parts a little left and right. Pan runs from -1 to 1; try 0.2 to 0.5 off centre and check that one side doesn't dominate.
- Kit pads share one track: there is no per-pad pan or track EQ. Use a copied patch to change one pad's tone. Put a sound on a separate track if it needs independent pan, EQ or a kick-only detector.

## Tech house reference ranges

Use these as a check for tech house if the user hasn't supplied a reference. The table spans four released tracks, each measured over a 16-second section with the audio measurement command below (about eight bars). Sections had steady beat-spaced lows and continuous energy through the mids and highs. Intros, breakdowns and gaps in the kick were left out.

| Whole-mix measure | Range across four tracks |
|---|---:|
| Loudness (`lufs`) | -10.7 to -10.3 LUFS |
| Low, below 100 Hz (`low_db`) | -2.1 to -1.3 dB |
| Low-mid, 100–500 Hz (`low_mid_db`) | -7.1 to -6.2 dB |
| Mid, 500–4000 Hz (`mid_db`) | -16.7 to -9.3 dB |
| High, above 4000 Hz (`high_db`) | -18.2 to -12.4 dB |

The four band levels are relative to full-band RMS, not dBFS. A sparse loop can land inside these bands and still be quieter than a full arrangement.

Use the user's own reference instead of the table when available. In this example, the reference groove runs from 66 to 82 **seconds** and the project's groove from 64 to 96 **beats**. Substitute the file paths and ranges for comparable sections:

```sh
fast-forward audio measure reference.mp3 --from 66 --to 82 --json
fast-forward -p song.ffp measure --from 64 --to 96 --tail 0 --json
```

Compare `lufs` and the four band fields, then listen at matched playback loudness so louder doesn't just sound better.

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

The kick peaks near -9 dBFS and the clap near -13. The bass RMS is within 1 dB of the kick RMS. The final loop measures about -12.4 LUFS with roughly 3.6 dB of limiting. Don't drive it harder just to match the reference table.

## Set final loudness

With the balance set, leave the master at 0 dB and start with `fast-forward master limiter on --gain-db 0`. Raise the input gain a little at a time, for example with `fast-forward master limiter on --gain-db 6`, and run `fast-forward measure --json` over the same section each time. Check `lufs`, `peak_dbfs` and `clipped_samples`. Keep the peak at or below the limiter ceiling (default -1 dBFS) and clipping at zero.

`limiter_reduction_db` is negative: -4 means 4 dB of reduction. If it goes past about 4 dB in magnitude, back off the drive and fix the balance rather than pushing harder. Listen for a flattened kick or a bass that pulls the whole mix down. If the balance already works, leave the mix quieter than the reference.
