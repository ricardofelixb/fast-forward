# e17s09: Knobs play the selected track's built-in patch

## Requirements
MODIFIED: **Before:** built-in patch parameters change only through `block set` and the patch panel. The rule that a factory patch is copied before its first edit lives in the GUI (crates/ff-ui/src/patch_panel.rs:404–416 picks the copy name `<name>-N`; `FactoryEdit::confirm` at :144–177 builds the batch after the user confirms). **After:** the eight knobs edit the selected track's built-in patch with no setup, page by page, and the factory-copy rule is shared.

- ff-core gains `pub fn factory_copy(project: &Project, track: &str) -> Option<(String, Vec<Command>)>` (in `crates/ff-core/src/catalog.rs` or beside it): when the track's sound is a factory patch it returns the copy name (`<name>-N`, the first unused N, as today) and `[PatchNew { name, from: Some(reference) }, TrackPatch { track, patch: name }]`; otherwise `None`. The patch panel uses it for the name and the batch; its confirmation prompt stays (decision m00213: the keyboard copies without asking, the window still asks).
- `crates/ff-engine/src/controller/knobs.rs`: `pub struct KnobMap` built from a `Patch` and the block catalog (`ff_core::block_catalog()`, crates/ff-core/src/blocks.rs:315):
  - Page 1 is curated: first filter `cutoff`, `resonance`; first env `attack`, `decay`, `sustain`, `release`; first lfo `rate`; amp `gain`. A slot whose block is missing is filled from the next parameter in the order below.
  - Further pages hold every remaining `Float`, `Integer` and `Choice` parameter in block order, eight per page. `Modulation` parameters are skipped.
  - Labels are short parameter names, eight characters at most (`Cutoff`, `Reso`, `Attack`, …); the second and later blocks of one kind add their number (`Attack2`).
- Steps per detent, clamped to the parameter's range: `Float` moves (max − min) / 100, but parameters in Hz or seconds move by the factor (max / min)^(1/100) so the low end stays fine; `Integer` moves 1; `Choice` moves to the next or previous value without wrapping. The value starts from the patch's current value, so it never jumps.
- A turn sends `BlockSet { patch, parameter: "<block>.<name>", value }` through `execute_gesture`. A gesture is one knob on one track; it ends when the knob is released (touch off), after 1.5 s without turns of it, or when another knob, page or track is used. When the sound is a factory patch, the first edit of the gesture is one batch: `factory_copy`'s commands followed by the `BlockSet` on the copy; later edits address the copy. One `undo` reverts the whole turn, including the copy.
- PageLeft and PageRight (without SHIFT) move between pages; the page is remembered per track for the session and starts at 1. The screen title is the track name, with `page/pages` and the patch name. A kit shows `Kit: no knobs`; a track with no sound shows `No sound`.
- Value text: Hz as `850Hz` or `2.0k`, seconds as `120ms` or `1.2s`, 0–1 values with two decimals, integers plain, choices by name. The bar shows the position in the range, logarithmic for Hz and seconds.
- Touching or turning a knob shows the detail view for that parameter until 1 s after release. Edits from other clients refresh the page when `revision` changes.

Decision: a curated first page plus every other parameter in block order, so the important controls sit under the fingers and nothing is unreachable. Rejected: soft takeover; HID knobs report relative steps (e17s03), so values never jump and takeover is not needed.

Reason for Depth: `KnobMap` is a pure function of the patch, testable without a session; the factory-copy helper moves to ff-core so the keyboard and the window name copies the same way.

Impact: `crates/ff-core/src/catalog.rs` (or a sibling module) and `crates/ff-ui/src/patch_panel.rs` 404–416 and 144–177; new `crates/ff-engine/src/controller/knobs.rs`; `controller/bindings.rs`, `controller/display.rs`. Dependents: the patch panel's factory flow and its tests crates/ff-ui/tests/patch_panel.rs, crates/ff-ui/tests/patch_nudge.rs, crates/ff-ui/tests/patch_library.rs; kit copies keep `kit::copy_before_edit` (crates/ff-ui/src/patch_panel/kit.rs:244) unchanged. Test gap: no test covers the copy name when `<name>-1` already exists, and none edits patches from outside the GUI or CLI.

Accepted limits: Kits, audio tracks, effects and returns get no knobs in this epic. Parameters are addressed by block id, so adding or removing blocks in the window reorders later pages. Knob steps are fixed at 100 per range with no fine mode.

## 17. Acceptance
- `crates/ff-core/tests/patches.rs`: `factory_copy` on a factory patch returns `<name>-1`, skips to `<name>-2` when `-1` exists, and returns `None` for a project patch.
- New `crates/ff-engine/tests/controller_knobs.rs`: the page-1 map of `factory:init` matches the curated list, and a patch without an lfo fills the slot from the next parameter; every page of every factory patch has unique labels of at most eight characters; three detents on Cutoff from 2000 Hz move it by the logarithmic factor three times; a `Choice` stops at its last value; turning a knob on a factory patch creates `<name>-1`, assigns it and sets the value, and one `undo` restores the factory patch on the track; two turns separated by a touch release make two undo steps; PageRight then PageLeft returns to page 1 and the page frame shows `2/N` in between; a kit track shows `Kit: no knobs`; a `block set` from another caller updates the shown value.
- `crates/ff-ui/tests/patch_panel.rs` and `crates/ff-ui/tests/patch_nudge.rs` pass unchanged.
