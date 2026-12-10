# e15s10: Draw plugin parameter lanes in the timeline

## Requirements
MODIFIED: **Before:** the timeline's automation mode shows `volume`, filter cutoffs and unresolved lanes, cycled with V (`TimelineShortcut::NextAutomationTarget`, `crates/ff-ui/src/timeline.rs` `next_target`). Dragged values round to 0.1 for dB targets and to 1 otherwise (`crates/ff-ui/src/timeline/automation.rs:301`). **After:**

- V also cycles through the track's existing parameter lanes, through e15s08's `Project::automation_targets`. The lane label shows `module/name` from the descriptor.
- On a note track with a CLAP instrument, Shift+V opens a search prompt (reuse `crates/ff-ui/src/prompt.rs` `Prompt`) over the track's automatable parameters. Typing filters by name and module, Up/Down choose, Enter shows that target, and Esc closes. The list comes from `plugin param list <track> --automatable`, fetched through `SessionHandle::execute` the first time it is needed. It is cached in a new `crates/ff-ui/src/param_catalog.rs` keyed by track ID and plugin ID, and refetched when the track's plugin changes. Add the binding to `AUTOMATION_MODE_KEYS` in `crates/ff-ui/src/keys.rs` so the key help lists it.
- A parameter target with no lane yet draws an empty lane using the cached range and default. The first click or drag dispatches `automation set <track> param:<id> <beat> <value>`, after which the stored descriptor drives the lane.
- Value rounding uses the target's range: for spans of 2 or less, 0.001 (0.0001 with Shift); dB targets keep 0.1; stepped targets snap to integers. Volume and cutoff dragging keep their present steps.
- An unresolved parameter lane is drawn like other unresolved lanes, greyed out with its stored name.
- Accessibility: the prompt and its rows are keyboard-reachable and expose their text like the existing prompts.

Impact: `crates/ff-ui/src/timeline.rs` (`shown_targets`, `next_target`), `timeline/automation.rs` (`envelope`, `ValueAxis`, rounding), `timeline/input.rs:227`, `keys.rs:541–555`, `app.rs`; new `param_catalog.rs`. New scene `tools/shot/plugin-automation.scene` opening a saved `tools/shot/plugin-automation.ffp`: a track assigned to `ff.fixture` with a Level lane and descriptor. The lane resolves from its descriptor even though the shot build has no fixture library, as `plugin-panel.scene` does. Tests: `crates/ff-ui/tests/automation_keys.rs`, `automation_mouse.rs`, `automation_view.rs`. Test gap: no UI test covers a target whose range is not dB or Hz, or a target chosen by search. About 360 authored lines.

Accepted limits: Values are plain CLAP values, not the plugin's text, on the axis and while dragging. The first Shift+V on a track without a live instance waits for a headless parameter listing. Hidden or non-automatable parameters are never offered.

## 17. Acceptance
- New `crates/ff-ui/tests/automation_params.rs` (fixture via `ff-clap/test-synth`): Shift+V on a fixture track lists Level only; typing `lev` and Enter shows the Level lane; a click dispatches exactly one `automation set t1 param:1 ...` to the right track; V cycles volume → Level lane; the label shows `Amp/Level`; a drag snaps to 0.001; after `track plugin` changes the plugin, the catalog refetches and the lane draws as unresolved.
- `automation_keys.rs`, `automation_mouse.rs` and `automation_view.rs` pass unchanged for volume and cutoff, including their rounding.
- `bash tools/shot.sh plugin-automation` passes; inspect both theme pictures for the lane label, range and envelope.
