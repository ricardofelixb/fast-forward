# e10s10: Browse, hear and assign e09 kits

3 BCPs. P1. Depends on e10s09. External gate: e09s01 through e09s07 merged on main, including the working rack, offline/live playback, preview descriptors and eight original maps. A plan or mock is not sufficient. Until then leave this story failing; s01 through s09 ship independently.

Accepted limits: integration only. No kit definitions, copied pad maps, new drum voices or rack DSP in e10.

## 3. Context and dependents

See `specs/epics/archive/e09-drum-rack/e09s05-kit-preview.md` and the two four-kit stories. Consume e09's authoritative iterable and typed playable payloads, not a catalog of labels maintained by hand. The shared resolver feeds file validation, engine query/media/session, DSP, CLI list/assign/audition, ff-ui patch_picker and patch_panel. Pre-rack tests do not exercise a patch shadowing a kit, an unmapped preview pad, or a panel treating a kit as an editable patch graph.

## 5. Requirements

#### MODIFIED: kits share the playable catalog

**Before:** e10 can ship without maps or any rack dependency.

**After:** Expose factory and project kits as kind kit, category drum, with their real origin and stable ID. Additional e09 voices are ordinary patch entries. Reuse e09 assignment, save/reopen and playback. Delegate preview to the e09s05 two-second beat; an explicit pitch selects a receive pad. Use e09's sparse-map fallback and empty-map error, not a second phrase generator. Both clients operate on the resolved row. Retain one-step assignment undo; auditions do not edit or start transport.

## 17. Acceptance

Test all eight original maps by identity against their definitions. Assert filter order agrees across CLI/B, the scheduled phrase hits mapped pads, rendering is audible and repeatable and audition leaves state unchanged. Preview a sparse project map and test the selected-pad-only case. Include project patch vs factory kit and project kit vs factory patch with the same name. Save/reopen both origins, undo and verify track usage, correct panel and no mutation of explicit factory refs on local rename. Audio tracks refuse assignment. Keep the 66 named patch checks independent; extend the installed smoke with an opt-in eight-kit list/assign/render loop. If kit presentation changes the window, extend library.scene and inspect both themes.

### Verification Script

```bash
set -euo pipefail
cargo nextest run -p ff-core -p ff-engine -p ff-dsp -p ff-cli -p ff-ui --locked -E 'test(kit_catalog)' && bash tools/installed-library.sh --with-kits
```
