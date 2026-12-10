# e17s10: Knobs play the selected track's CLAP instrument

## Requirements
ADDED: **After:** on a track hosting a CLAP instrument the eight knobs edit its automatable parameters, eight per page, through e15's `plugin param set`, with no setup.

- Map: `PluginParamList { track, find: None, automatable: true }` (e15s02) gives the parameters; they are taken in the order that list returns (by parameter ID, crates/ff-engine/src/query/plugin_params.rs:39) and paged eight at a time. Labels are the parameter names cut to eight characters; the title shows the plugin name and `page/pages`. The list is fetched when the track is selected, when its plugin changes and after undo or redo of a plugin change (seen through `revision`), not on every turn.
- Steps: one detent moves (max − min) / 100 for continuous parameters and 1 for stepped ones (`flags.stepped`), clamped to the range, starting from the reported `value`, so values never jump.
- Set: a turn sends `PluginParamSet { track, param: <id>, value, text: false }` (e15s03, live through e15s05) through `execute_gesture` with the same gesture rule as e17s09 (one knob on one track until release, 1.5 s idle or another control). A live set captures the plugin's state and may take up to 250 ms, so sets run on a second controller worker thread with at most one request in flight: turns that arrive meanwhile only move the target, and the latest target is sent next. The screen shows the target at once and the reply's `param.text` when it arrives.
- Errors from list or set (`clap_unavailable`, `plugin_no_params`, `param_read_only`, …) show as a one-second message; a track whose plugin has no automatable parameters shows `No parameters`.
- PageLeft and PageRight move between pages as in e17s09.

Reason for Depth: the worker thread keeps the HID read loop responsive while e15s05 captures state, without adding a buffer to e15's command.

Impact: `crates/ff-engine/src/controller/knobs.rs` (a CLAP source beside the patch source), a worker in `controller.rs`, `controller/bindings.rs`. Depends on e15s02 (list), e15s03 (set command) and e15s05 (live set path); does not change them. Dependents: none outside the controller. Test gap: e15 tests cover single sets; none cover a burst of sets from one gesture, or the undo step it leaves.

Accepted limits: Parameters come in ID order, not the plugin's declaration order, because e15s02 sorts by ID and `ff_clap::Param` (crates/ff-clap/src/params.rs:10–28) keeps no declaration index; most plugins assign IDs in declaration order. No curated pages for particular plugins and no plugin-provided remote-control pages (the CLAP remote-controls extension). Each completed set captures the plugin state, so a fast turn sends fewer sets than detents; the final value is always sent.

## 17. Acceptance
- New `crates/ff-engine/tests/controller_clap.rs` using the ff-clap test-synth fixture through `crates/ff-engine/tests/support/plugin.rs`, in a session with simulated output: the page frame lists the fixture's automatable parameters in ID order; ten quick detents on knob 1 end with the parameter at its start plus ten steps and `plugin param get` agrees; one `undo` restores the start value; a stepped parameter moves by 1; a non-plugin error code from the set reaches the screen as a message.
- `crates/ff-engine/tests/controller_knobs.rs` still passes.
