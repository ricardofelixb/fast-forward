# e13s10: Teach edits that leave the rest of the song alone

## Requirements
ADDED: the hand-written reference `crates/ff-cli/skill/references/targeted-edits.md`, linked from SKILL.md. The user says "darker bass" or "drop the drums in bar 9" and expects that part to change and nothing else. This reference teaches the edit and the evidence for "nothing else".

What the reference teaches:

- The loop for every revision.
  1. Before: `fast-forward state --json > before.json` and `fast-forward render before.wav`.
  2. Make the smallest edit, by ID.
  3. After: `fast-forward state --json > after.json`, `fast-forward render after.wav`, then `diff before.json after.json` and `fast-forward audio compare before.wav after.wav --json`.
  4. Report: what you changed (IDs and bars), which bars are sample-identical, and any side effect.
- Bars and beats. In 4/4, bar N starts at beat `(N − 1) × 4`; bar 9 is beats 32 to 36. `fast-forward audio compare` uses the same beats.
- Three kinds of evidence and what each proves.
  - The state diff shows the data that changed. `fast-forward state --json` is stable, so every other line is proof that track, clip, note and setting are unchanged.
  - `fast-forward measure --track t3 --json` equal before and after proves that track's own sound is unchanged.
  - Windows missing from `changed` in `fast-forward audio compare` are sample-identical in the mix. This is the only proof about what the user hears.
- Prefer edits that keep IDs: `fast-forward note set`, `fast-forward note remove`, `fast-forward automation set`, `fast-forward track mute`, `fast-forward track volume`, `fast-forward block set` on a patch only this track uses. They leave every other bar sample-identical. Removing and re-adding, and `fast-forward clip copy`, give notes new IDs.
- Expected spill, to report and not to hide:
  - A tail (reverb, delay, release) reaches into the next window.
  - A sidechain compressor or the master limiter reacts to the changed track, so other tracks move in the bars where it changed.
  - Notes with new IDs re-seed their noise: drums and noisy patches differ sample by sample with `level_change_db` within about 0.1 dB. Say "same notes, new noise", not "unchanged".
  - A patch shared by two tracks changes both; copy it first (see the sound reference).
- The example "drop the drums in bar 9", both ways.
  - Keeping IDs: four volume breakpoints on the drum track around the bar (0 dB just before beat 32, −60 dB at 32, −60 dB just before 36, 0 dB at 36), as one `fast-forward batch`. Every other bar stays sample-identical. The floor is −60 dB, not silence; say so.
  - True removal when the bar is a repeat of a looped clip: there is no clip split, so shorten the loop, copy the clip to the next bar and loop the copy (`fast-forward clip loop c1 8`, `fast-forward clip copy c1 36`, `fast-forward clip loop c4 7`). The later bars get new note IDs, so they show in `changed` with a level change near zero.
- Going back. Live: `fast-forward undo` straight after your own edit (see the session reference). On disk: copy `song.ffp` before the edit and copy it back.
- A tempo change moves every window: compare only renders made at the same tempo.

Facts measured for this plan on a four-bar test song at 120 BPM: after the breakpoint dip on bar 3, a sample diff of the two renders was 0.0 in the windows at beats 0, 4 and 12 and 0.26 full scale at beat 8; `fast-forward measure --track` on the bass was byte-equal before and after; the drum track read −71.7 dBFS peak in the dipped bar. In the 16-bar walk-through the copy-and-loop way made bars 9 to 16 differ with 0.02 to 0.03 dB level change on the drum track, and the whole-mix peak rose from −9.52 to −9.26 dBFS because the sidechained bass was no longer ducked in bar 9.

Worked examples: `<!-- run: drop-drums-keep-ids -->` and `<!-- run: drop-drums-remove -->`, each on a small project built in the block, each ending with `fast-forward audio compare`.

Dependents and gaps. This is the first use of `fast-forward audio compare` (e13s01) on real renders of real edits; its own tests use single-bar changes. No existing test states that automation on one track leaves other bars of the mix sample-identical, or that a copied clip re-seeds noise; `crates/ff-engine/tests/automation.rs` and `crates/ff-dsp/src/voice.rs:57-58` hold the behaviour. If a later change seeds noise another way, the second assertion below fails and the reference's sentence on new IDs has to change with it, which is the wanted outcome.

Accepted limits: evidence is per window of the whole mix; there are no stems, so "the bass is unchanged in bar 9" rests on `fast-forward measure --track`. The dip leaves the track 60 dB down. `diff` is assumed on the user's machine; the reference says to compare the two state files with any tool when it is missing.

## 17. Acceptance
Tests named `skill_targeted*`, plus `skill_gate*` and `skill_print*`.

- `fast-forward skill --reference targeted-edits` prints the reference with the loop, the three kinds of evidence, the spill list and both ways of the example.
- `run: drop-drums-keep-ids` runs clean. The final compare lists only the window of the dipped bar (and at most the window before it, for the ramp); every other window is absent from `changed`. The second track's `fast-forward measure --track` reply is equal before and after. The state before and after differs only inside the drum track's `automation`.
- `run: drop-drums-remove` runs clean. The dropped bar shows a level drop on the drum track's range; every later bar that is listed has `level_change_db` within 0.5 dB; the bars before the drop are absent from `changed`.
- SKILL.md links the reference and stays within 100 lines; the reference stays within 200.
