# e16s17: Draw and search CLAP insert parameter lanes in the timeline

## Requirements
MODIFIED: **Before:** e15s10 lets the timeline's automation mode cycle volume, cutoffs and `param:` lanes with V. Shift+V on a note track with a CLAP instrument opens a search prompt over `plugin param list <track> --automatable`, cached in `crates/ff-ui/src/param_catalog.rs` by track ID and plugin ID. An unresolved parameter lane is drawn greyed out. **After:**

- Shift+V works on any track, note or audio, that has a CLAP instrument or at least one CLAP insert. The prompt lists the instrument's automatable parameters first, then each CLAP insert's in chain order. Each insert row reads `<plugin name> · <module/name>`, or `<insert ID> · <module/name>` when the plugin isn't installed. Typing filters by plugin name, module and parameter name. Enter shows that target, and the first click or drag dispatches `automation set <track> <insert>.param:<id> <beat> <value>`.
- `param_catalog.rs` keys its cache by plugin target (track ID or insert ID) and plugin ID. Each insert's list comes from `plugin param list <insert> --automatable` (e16s13) when first needed. It is fetched again when the insert's plugin changes and dropped when the insert is removed.
- V cycles through existing insert lanes after the instrument's lanes, through e16s16's `Project::automation_targets`. The lane label shows the plugin name and `module/name` from the descriptor. Value rounding follows the e15s10 rules for the descriptor's range and `stepped`. An insert lane that no longer resolves is drawn like other unresolved lanes.
- Help text for Shift+V says "Search plugin parameters".
- New shot scene `tools/shot/effect-automation.scene` opens a saved `tools/shot/effect-automation.ffp`: a track with an `ff.effect` insert and a Feedback lane with its descriptor. The lane resolves from the descriptor without the fixture library, like `plugin-automation.scene`.

Reason for Depth: keying e15s10's catalog by plugin target, not by track, is the only structural change. The prompt, lane drawing and rounding are e15s10's.

Dependencies: [OK] e15s10 (timeline parameter lanes and prompt), e16s16 (insert lanes).

Impact: `crates/ff-ui/src/param_catalog.rs` (target keys, insert lists), `crates/ff-ui/src/timeline.rs` (`shown_targets`, `next_target`, the Shift+V gate on track kind), `crates/ff-ui/src/timeline/automation.rs` (lane labels), `crates/ff-ui/src/keys.rs` (help text), new scene and `.ffp`. Tests that depend on it: `crates/ff-ui/tests/automation_params.rs` (from e15s10), `crates/ff-ui/tests/automation_keys.rs`, `crates/ff-ui/tests/automation_mouse.rs`, `crates/ff-ui/tests/automation_view.rs`. Test gap: no UI test draws a lane for a plugin that isn't the track's instrument, or uses an audio track's plugin lanes. About 300 authored lines.

Accepted limits: Return effect parameters don't appear, because returns have no lanes. Values on the axis are plain CLAP values, as in e15s10.

## 17. Acceptance
- `crates/ff-ui/tests/automation_params.rs`, with the fixture:
  - On a fixture synth track with an `ff.effect` insert, Shift+V lists Level, then `Fixture Effect · Feedback` and `Fixture Effect · Mix`. Typing `feed` and Enter shows the Feedback lane, and a click dispatches exactly one `automation set t1 i1.param:1 …`.
  - V cycles volume, Level, then Feedback.
  - On an audio track with an `ff.effect` insert, Shift+V lists the insert's parameters.
  - After the insert is removed, its lane draws as unresolved and the catalog entry is gone.
- `automation_keys.rs`, `automation_mouse.rs` and `automation_view.rs` pass unchanged.
- `bash tools/shot.sh effect-automation plugin-automation` produces both theme pictures for each scene, and the lane label, range and envelope are looked at.
