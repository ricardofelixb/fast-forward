# e10s08: Original drum sounds with a fixed preview hit

## 1. Story

Ship fifteen single drum voices as normal playable patches, all category drum. Use pitch envelope plus oscillators for kicks/toms, filtered noise and short envelopes for snares/hats, mixed or resonant transients for percussion. Assign these default preview notes and a quarter-beat gate at velocity 100:

5 BCPs. Risk P1. Depends on: e10s03, e10s05, e10s07. One PR; no new packages.

Accepted limits: These are individual playable drum patches, not e09 kits. No samples, pad assignments or dependency on e09 voices.

## 3. Context and dependents

Add embedded patches/*.json and their rows in the s01 catalog. Review ff-core model/patches.rs lookup and model/file.rs validation through catalog tests; engine query/media, picker order, CLI patch output snapshots and ff-dsp/tests/factory_kit.rs consume new rows without new runtime lists. Keep legacy six-name DSP assertions; they do not cover these new sounds. Existing picker count/last-row and CLI snapshot assumptions must not make other registered sounds invisible. Missing coverage: picker audition currently passes an explicit track pitch; exercise the observed audition event and offline drum transient, not just metadata.

## 5. Requirements

#### ADDED: Original drum sounds with a fixed preview hit

**Before:** The melodic preview follows track pitch and drum timbres have no guaranteed useful hit.

**After:** Ship fifteen single drum voices as normal playable patches, all category drum. Use pitch envelope plus oscillators for kicks/toms, filtered noise and short envelopes for snares/hats, mixed or resonant transients for percussion. Assign these default preview notes and a quarter-beat gate at velocity 100:

| Notes | Three distinct designs per role |
| --- | --- |
| 36 | sinking-hide (bent sine kick), blunt-foot (driven thump), ticking-root (click and sub) |
| 38 | grain-snap (noise crack), taut-shell (ringing body), brushed-rim (soft tail) |
| 42 | tight-fizz (closed burst), tilted-spray (bandpass), hanging-silk (long release) |
| 45 | deep-clay (low falling tom), twin-skin (two resonances), dry-cup (short hollow tom) |
| 60 | wood-fleck (knock), sand-stitch (shaker), bright-rivet (metallic ping) |

B and CLI use the same fixed-hit default regardless of current melody. Explicit CLI note parameters override defaults; ordinary note playback remains pitched. Do not map these sounds into kits here.

## 17. Acceptance

Use checked expected names/categories for this batch, not total files or total global rows. Every ID resolves uniquely, lists and assigns via the catalog, parses with no sampler, reaches output and has a meaningful family tag. Include a synthetic extra factory voice in a test view: it remains discoverable and does not affect subset validation. Record one original design note per name (blocks, envelope or modulation, musical use); no outside assets, preset parameters or borrowed names. Extend the oracle to the 66 named entries and their specified categories; global totals may be higher. Apply level, transient and normalized duplicate checks using the hit window (including onset) and release, not a late silent chord window. Test two default previews generate the same event data and render deterministically from reset. Test B on a track with a high first note and CLI default vs explicit pitch, no project/undo mutation. Compare neighboring hits by ear and record distinctions.

### Verification Script

```bash
set -euo pipefail
cargo nextest run -p ff-dsp --locked -E 'binary(library_sounds)' && cargo nextest run -p ff-ui -p ff-cli -p ff-core --locked -E 'test(drum) | binary(catalog)'
```
