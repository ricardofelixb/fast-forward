# e10s06: Original bass and lead sounds

## 1. Story

Add nine basses and nine leads. The following names define the batch; their descriptors are design targets, not cosmetic variations.

5 BCPs. Risk P2. Depends on: e10s02. One PR; no new packages.

Accepted limits: Existing synthesis only, no alteration to the six older graphs.

## 3. Context and dependents

Add embedded patches/*.json and their rows in the s01 catalog. Review ff-core model/patches.rs lookup and model/file.rs validation through catalog tests; engine query/media, picker order, CLI patch output snapshots and ff-dsp/tests/factory_kit.rs consume new rows without new runtime lists. Keep legacy six-name DSP assertions; they do not cover these new sounds. Existing picker count/last-row and CLI snapshot assumptions must not make other registered sounds invisible.

## 5. Requirements

#### ADDED: Original bass and lead sounds

**Before:** Only sub-bass and lead cover these two roles.

**After:** Add nine basses and nine leads. The following names define the batch; their descriptors are design targets, not cosmetic variations.

| Category | Original names and contrasts |
| --- | --- |
| bass | reed-bass (bandpass square), sinking-root (pitch fall), felt-sub (soft sine), bitten-low (short drive), twin-grain (detuned saw), hollow-step (gated square), round-knock (percussive triangle), slow-throat (filter swell), restless-floor (LFO movement) |
| lead | narrow-beam (thin highpass), curled-wire (vibrato), split-flare (detuned pair), dry-edge (clipped rasp), soft-spire (rounded attack), pulse-thread (square tremolo), dusk-whistle (sine breath), bent-glint (pitch envelope), echo-ribbon (spaced repeats) |

Use contrast in articulation, spectrum and movement, not merely volume/octave changes. Add a test-only expected subset starting with the six legacy IDs. Stage additions there as batches land. This test oracle is not a runtime registry. Record family tags such as sine, hollow, driven, motion or space; at least three families per new melodic category.

## 17. Acceptance

Use checked expected names/categories for this batch, not total files or total global rows. Every ID resolves uniquely, lists and assigns via the catalog, parses with no sampler, reaches output and has a meaningful family tag. Include a synthetic extra factory voice in a test view: it remains discoverable and does not affect subset validation. Record one original design note per name (blocks, envelope or modulation, musical use); no outside assets, preset parameters or borrowed names. Render each new design at fixed pitch (36 bass, 60 lead), velocity 100, 120 BPM, with release captured and neutral gain. Require finite samples, peak between -18 and -3 dBFS, no clipping. Compare gain-normalized same-category renders; reject identical envelopes/waveforms and audition the closest pair by normalized spectral brightness, attack and late/early RMS. Document what distinguishes each near pair. A gain-only duplicate must fail the comparison. Keep legacy chord-level/spectral checks unchanged.

### Verification Script

```bash
set -euo pipefail
cargo nextest run -p ff-dsp --locked -E 'binary(factory_kit) | binary(library_sounds)' && cargo nextest run -p ff-core --locked -E 'binary(catalog)'
```
