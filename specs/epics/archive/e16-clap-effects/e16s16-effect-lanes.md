# e16s16: Automate CLAP insert parameters, live and offline

## Requirements
MODIFIED: **Before:** e15s08 adds `param:<id>` automation lanes on a track, resolved against the track's CLAP instrument and stored with a `param` descriptor `{plugin, name, module, min, max, default, stepped}`. e15s09 turns enabled, resolved lanes into `ParamEdge`s with a pure function in `crates/ff-dsp/src/automation.rs`, offline through `Hosted::prepare` and `refill`, and live through `Change::Params(usize, Option<Arc<[ParamLane]>>)`. **After:**

- A lane on a track can target a parameter of one of that track's CLAP inserts, as `<insert>.param:<id>`, for example `i2.param:1`. `automation set | move | enable | remove | clear | list` accept `<insert>.param:<id>`, `<insert>.param:<name>` and `<insert>.param:<module/name>`. Preparation (`crates/ff-engine/src/sound_library.rs`) rewrites names to the ID with `find_param` on the effect, and fills the descriptor from the live effect or `describe_state`, as e15s08 does.
- Resolution (`resolve_automation_target`, `crates/ff-core/src/model/automation.rs:78`) never loads a plugin. An insert lane resolves when the track has a CLAP insert with that ID whose `clap_id` equals the descriptor's `plugin`. It ignores bypass. A lane whose insert was removed or replaced is kept, stays silent and is listed as unresolved. `validate_automation` checks such lanes as e15s08 does.
- `automation targets t1` adds one row per qualifying parameter of each CLAP insert, with the `<insert>.param:<id>` target and its insert ID. `Project::automation_targets` yields resolved insert lanes, so the timeline sees them.
- Offline: `Render::prepare_plugins` (e16s04) gives each `ClapSlot` its insert's lanes, and the slot passes the e15s09 edges for each 64-frame block, from the song frame of the block's first input frame.
- Live: the lanes prepared for a track are grouped by owner, the instrument or a CLAP insert ID. `Change::Params` carries the group for one owner, and the mixer routes an insert group to the `ClapSlot` with that ID. Replaced lanes retire through `Retired`. Each slot keeps preallocated "last sent" values that reset on seek, loop wrap, transport start, effect replacement and revision load. While stopped, the slot sends the value at the playhead once.
- A bypassed insert receives no events. When bypass is turned off, it resends current values.

Reason for Depth: the insert ID prefix reuses e15s08's descriptor, validation and listing and e15s09's edge function. The only new part is routing edges to the right slot.

Dependencies: [OK] e15s08 and e15s09 (lanes and edges), e16s13 (effect parameter lookup), e16s04 and e16s05 (slots).

Impact: `crates/ff-core/src/model/automation.rs` (target parsing, resolution, targets, validation), `crates/ff-engine/src/sound_library.rs` (preparation for insert targets), `crates/ff-engine/src/query.rs` (`automation targets`), `crates/ff-dsp/src/clap_effect.rs` (edges per block, last-sent values), `crates/ff-dsp/src/mixer.rs` (`Change::Params` owner, routing, `Retired`), `crates/ff-dsp/src/render.rs`, `crates/ff-cli/src/output.rs` (insert lane labels), snapshots, skill. Tests that depend on it: `crates/ff-core/tests/automation_targets.rs`, `crates/ff-core/tests/file.rs`, `crates/ff-engine/tests/plugin_automation.rs`, `crates/ff-engine/tests/realtime.rs`, `crates/ff-cli/tests/automation_params.rs`, `crates/ff-cli/tests/automation.rs`. Test gap: no lane drives anything but the track's own instrument, volume or filter. About 420 authored lines.

Accepted limits: Return effects can't be automated, because returns have no lanes. Insert automation steps every 64 frames, as in e15s09.

## 17. Acceptance
- `crates/ff-core/tests/automation_targets.rs`:
  - `i1.param:1` resolves on a track with an `ff.effect` insert `i1`, and is unresolved after the insert is removed or replaced by another plugin.
  - Lanes without an insert prefix behave as in e15s08.
  - A song with an insert lane round-trips byte-identical.
- `crates/ff-cli/tests/automation_params.rs`, with `-p`:
  - `automation set t1 i1.param:feedback 0 0` and `… 16 0.9` store `i1.param:1`.
  - `automation targets t1 --json` lists the insert's Feedback and Mix.
  - `measure --track t1` over the last bars reports a longer tail than over the first bars.
- `crates/ff-engine/tests/plugin_automation.rs`:
  - A live pass with an insert lane is sample-identical to the offline render.
  - A seek resends the current value.
  - A bypassed insert receives no events.
- `crates/ff-engine/tests/realtime.rs`: insert lane playback allocates nothing on the audio thread.
- The commands snapshot is reviewed. sound-and-mix.md shows insert parameter automation, and the skill tests pass.
