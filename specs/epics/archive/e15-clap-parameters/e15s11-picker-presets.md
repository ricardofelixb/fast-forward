# e15s11: Browse and load presets in the instrument picker

## Requirements
Precondition: the instrument picker's Plugins category from job fast-forward-60312b (branch `work/plugins-in-instrument-picker-60312b`: `Category::Plugins`, `RowId`, `Entry`, `Sounds`, `crates/ff-ui/src/plugin_catalog.rs`, the `picker-plugins` shot fixture support in `tools/shot.sh`) is merged into main. If it is not, stop and report rather than re-implementing it.

MODIFIED: **Before:** `PatchPicker` in `Mode::Browse` (`crates/ff-ui/src/patch_picker.rs`) lists native sounds and, with fast-forward-60312b, installed plugins (`Category::Plugins`, Enter dispatches `track plugin`). **After:**

- When the picker's track has a CLAP instrument, a `Presets` category follows `Plugins`. Its rows are the assigned plugin's presets: the name, with category and collection as secondary text. Search filters them by name, category, collection and features, like `plugin preset list --find`. Enter dispatches `plugin preset load <track> <ref>` through a new `Decision` that, unlike `Decision::Choose`, keeps the picker open on the loaded row so presets can be tried one after another (`crates/ff-ui/src/app.rs` `picker_decision`). Presets cannot be auditioned, so Space does nothing and the hint omits it, as in `PLUGIN_HINT`.
- Presets come from `plugin preset list <track> --no-wait`, polled once per frame only while the index is incomplete, so drawing never waits. Until it completes, a single disabled row reads `Indexing presets…`. The result is cached per track ID and plugin ID for the picker's life (`RowId` gains a preset variant keyed by `ref`). The category is hidden when the plugin reports `supported: false` or has no presets, and refreshes when the track's plugin changes.
- A failed load shows its error in the status line like other failed commands (`App::fail`) and leaves the picker open.
- Keyboard and pointer reach the new category and rows like the existing ones.
- Skill: sound-and-mix.md's picker sentence mentions the Presets category.

Impact: `crates/ff-ui/src/patch_picker.rs` (`Category`, `categories`, `entries`, `RowId`, `Entry`, hints, decision handling), `crates/ff-ui/src/app.rs` dispatch, `plugin_catalog.rs` or a sibling preset cache, `tools/shot.sh` (generalise the `picker-plugins` fixture check to a list of scenes that need the fixture), new `tools/shot/picker-presets.scene`. Tests: `crates/ff-ui/tests/patch_picker.rs`. Test gap: the picker never polls an incomplete command result or shows a non-sound row. About 320 authored lines.

Accepted limits: Only the assigned plugin's presets are shown; picking another plugin's preset first needs `track plugin`. The picker does not mark which preset is loaded after the song reopens. Indexing starts the first time the category is opened.

## 17. Acceptance
- `crates/ff-ui/tests/patch_picker.rs`: a fixture track shows `Presets` after `Plugins`; a native track does not; the indexing row appears before the index completes without blocking a frame; `quiet` filters to `Quiet`; Enter dispatches one `plugin preset load t1 plugin#...` to the correct track and keeps the picker open; a failed load shows its message in the status line; Space does nothing on a preset row.
- `bash tools/shot.sh picker-presets` and `bash tools/shot.sh picker-plugins` pass; inspect both theme pictures of the new scene.
- `cargo nextest run -p ff-cli --locked -E 'test(skill_)'` passes.
