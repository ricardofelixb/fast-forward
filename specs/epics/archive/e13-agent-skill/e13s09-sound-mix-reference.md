# e13s09: Teach sound and mix changes from plain words

## Requirements
ADDED: the hand-written reference `crates/ff-cli/skill/references/sound-and-mix.md`, linked from SKILL.md. The user steers by ear in plain words; this reference maps those words to the smallest native edit and to the reading that shows the edit took.

What the reference teaches:

- Finding sounds. `fast-forward patch list --category bass`, `--kind`, `--search`, `fast-forward patch show factory:reed-bass`, `fast-forward kit list`, `fast-forward kit show factory:rack-studio` (pads 36 Kick, 37 Rim, 38 Snare, 39 Clap, 42 Closed Hat, 45 Low Tom, 46 Open Hat, 50 High Tom), `fast-forward patch audition factory:pluck` in a live session, `fast-forward track patch t3 factory:reed-bass` to swap.
- Editing a sound. Factory patches are read-only ("is a factory patch. Copy it first"): `fast-forward patch new darkbass --from factory:reed-bass`, `fast-forward track patch t3 darkbass`, then `fast-forward block set darkbass filter1.cutoff 120`. `fast-forward blocks` lists block kinds and parameters. A patch is shared by every track that uses it (`fast-forward patch list` shows which), so copy before changing one track's sound.
- A word table, each row with the edit and the check:
  - darker or brighter: filter cutoff on a copied patch, or a track EQ insert; `centroid_hz` from `fast-forward measure --track t3` falls or rises.
  - louder or quieter: `fast-forward track volume`; `rms_dbfs` moves by the same amount. The whole mix: `fast-forward master volume`.
  - left, right, wider: `fast-forward track pan`.
  - punchier, tighter, pumping: a compressor insert, with `--detector t1` for sidechain; `fast-forward track insert list t3`.
  - more space, echo: `fast-forward return add`, `fast-forward return effect add`, `fast-forward send set`; `fast-forward measure --return r1`.
  - fade, sweep, build: `fast-forward automation targets t3 --json` to see what the track's patch exposes, then `fast-forward automation set`. A patch without a filter exposes only `volume` (seen with `factory:sub-bass`; `factory:reed-bass` exposes `filter1.cutoff`).
  - out for a while: `fast-forward track mute`, or volume automation for a bar range.
- What the reading proves. `centroid_hz` going down proves the track got darker by that measure, not that it is the bass the user wanted; say the number and ask.
- Limits to say plainly: no time-stretch, WAV export only, and kit pads are patches, so a pad sound is edited the same way.

Worked example `<!-- run: darker-bass -->`: on a small project, copy a factory bass, assign it, lower the cutoff.

Dependents and gaps. The table quotes commands from `crates/ff-cli/tests/patches.rs`, `inserts.rs`, `returns.rs`, `automation_targets.rs` and `effects_and_kit.rs` territory; all parse through the e13s06 gate. Pad numbers and patch names come from the factory library, which `crates/ff-cli/tests/library.rs` snapshots; the run check below fails if `factory:reed-bass` loses its filter. No existing test ties a parameter change to `centroid_hz` on one track while proving another track unchanged.

Accepted limits: the table is a starting vocabulary, not a mixing course. It names one edit per word; the agent may combine them.

## 17. Acceptance
Tests named `skill_sound*`, plus `skill_gate*` and `skill_print*`.

- `fast-forward skill --reference sound-and-mix` prints the reference with the sections above; every row of the word table carries at least one `fast-forward` command.
- `run: darker-bass` runs clean. The test measures the bass track before and after the block: `centroid_hz` is lower after; a second track's `fast-forward measure --track` reply is equal before and after; `fast-forward patch list --origin project` shows the copy in use.
- `fast-forward block set factory:reed-bass filter1.cutoff 120` on a fresh project fails with the factory-patch message the reference quotes.
- Every patch and kit name in the reference exists in `fast-forward patch list --json` or `fast-forward kit list --json`.
