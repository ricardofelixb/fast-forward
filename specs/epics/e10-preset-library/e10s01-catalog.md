# e10s01: One catalog for every sound

## 1. Story

Browse the same ordered entries from the CLI and B without changing their existing presentation.

5 BCPs. Risk P1. Depends on: none. One PR. No new packages.

Accepted limits: No new factory designs, CLI flags, kit playback or project file format.

## 3. Context and dependents

Reason for Depth: the catalog is the common boundary for metadata, lookup and enumeration, so adding a sound cannot update playback but miss the browser. Replace the sources in crates/ff-core/src/patch.rs and model/patches.rs; inspect lib.rs exports and model/file.rs validation. Dependents: ff-ui patch_picker.rs and patch_panel.rs, ff-engine query.rs and media.rs, CLI output/patches.rs, picker tests and DSP factory_kit.rs. Their existing tests cover the six, not duplicate identities, slot-independent init or growing the catalog. Keep UI appearance and CLI output unchanged in this refactor.

## 5. Requirements

#### MODIFIED: One catalog for every sound

**Before:** patch.rs builds a LazyLock array from six include_str! calls. init_patch indexes element zero. The picker and query each join factory and project rows themselves.

**After:** Browse the same ordered entries from the CLI and B without changing their existing presentation.
Embed each graph exactly once, in one factory definition with kind, name, origin, category, tags and preview policy. Expose a core catalog view that adds project entries in creation order, plus identity and typed payload access. Keep factory_patches consumers working through a derived view; look up init by its invariant identity, not position. Preserve factory order init/basic, warm-pad/pad, sub-bass/bass, pluck/pluck, lead/lead, keys/keys. Reserve kind kit but publish no placeholder. Project patches have null category and melodic preview. Extra playable e09 voices take ordinary factory rows; no filter restricting the available sounds to e10 membership.

## 17. Acceptance

Test stable order of the six as a subset; validate unique (origin,name) across kinds, identity/graph name agreement, parseability, preview bounds and nonempty factory categories. Reordering a test table must not change init resolution. Compare CLI/picker order with the core view, including project rows. Keep legacy DSP tests intact.

### Verification Script

```bash
set -euo pipefail
cargo nextest run -p ff-core --locked -E 'binary(catalog)' && cargo nextest run -p ff-cli -p ff-ui -p ff-engine -p ff-dsp --locked -E 'binary(patches) | binary(patch_picker) | binary(factory_kit) | binary(media)'
```
