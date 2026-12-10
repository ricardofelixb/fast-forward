# e16s03: Add CLAP effects to a track's insert chain

## Requirements
MODIFIED: **Before:** `InsertKind` is `Eq | Compressor` and `InsertEffect` (serde tag `kind`) is `Eq { bands } | Compressor { settings, detector }` (`crates/ff-core/src/model/inserts.rs`). `track insert add <track> <kind>` accepts `eq` or `compressor` (`crates/ff-core/src/registry.rs` around 636–745). After e15s03, a CLAP instrument's identity is `TrackSound::Clap { clap_id, assignment, revision, state }` (`crates/ff-core/src/model.rs`). **After:**

- The `clap_id`, `assignment`, `revision` and `state` fields move into one shared `ClapSound` type. `TrackSound::Clap` and the new `InsertEffect::Clap(ClapSound)` both use it. A CLAP insert serialises as `{"id": "i4", "kind": "clap", "bypassed": false, "clap_id": "…", "state": "<base64>"}`. `state` is left out until a state is captured, and it uses the existing base64 `clap_state` codec with its 16 MiB limit. `assignment` and `revision` are not serialised. A new insert gets a new assignment and revision. Songs without CLAP inserts save byte-identical.
- `track insert add <track> clap --plugin <id>` adds a CLAP insert at the end of the chain and replies with its insert ID from the project-wide insert counter. `clap` without `--plugin` fails with `missing_plugin`, and `--plugin` with `eq` or `compressor` fails with `unexpected_plugin`. Engine preparation (`crates/ff-engine/src/sound_library.rs` `prepare`, beside `prepare_plugin` at 190) checks the ID against `installed_plugins()` and fails with `clap_discovery` or `clap_effect_not_found` ("… is not an installed CLAP effect."). The same check runs for `-p` through `crates/ff-cli/src/route.rs`.
- `track insert bypass`, `move` and `remove`, undo, redo and `batch` work unchanged for CLAP inserts. `track insert eq` and `track insert compressor` on a CLAP insert fail with `wrong_insert_kind`.
- `track insert list` (`crates/ff-engine/src/query.rs:276`) shows a CLAP insert as `{"id", "kind": "clap", "bypassed", "plugin": "<clap_id>", "state_bytes": N}`, never the base64 blob, and its text output (`crates/ff-cli/src/output.rs:511`) prints the plugin ID. `state --json` keeps the file shape, as it does for instruments.
- File validation (`validate_inserts`) rejects an empty `clap_id` and a state that is too large, with the file errors used for instruments.
- Until e16s04, ff-dsp compiles a CLAP insert as the existing pass-through `Processor::Unavailable` (`crates/ff-dsp/src/inserts.rs:24`), so audio passes it unchanged.

Reason for Depth: `ClapSound` gives instruments and effects one identity for capture, revisions and state, so e15's capture and revision rules apply to effects without a copy of them.

Dependencies: [OK] existing serde and base64 codec. No new crates.

Impact: `crates/ff-core/src/model.rs` (`TrackSound::Clap`, `capture_clap_state`, `keeps_clap_source` at 54, `same_clap_assignment` at 330 and their e15s03 revision variants), `crates/ff-core/src/model/inserts.rs` (`InsertKind`, `InsertEffect`, `add_insert`, `validate_inserts`), `crates/ff-core/src/model/clap_state.rs`, `crates/ff-core/src/registry.rs` (`InsertAdd` gains `plugin`), `crates/ff-engine/src/sound_library.rs`, `crates/ff-engine/src/query.rs:276`, `crates/ff-cli/src/output.rs:511`, `crates/ff-cli/src/route.rs`. The match on `InsertKind` in `crates/ff-ui/src/patch_panel/effects.rs:226` needs only to compile; the UI comes in e16s11. Tests that depend on it: `crates/ff-cli/tests/inserts.rs` (40, 78, 165), `crates/ff-engine/tests/plugin_state.rs` (it uses `TrackSound::Clap`), `crates/ff-ui/tests/track_effects.rs`. Test gap: no test saves an insert holding opaque state. About 400 authored lines.

Accepted limits: Until e16s04, a CLAP insert is not processed and audio passes it unchanged. Its state is the plugin default until a live instance is captured (e16s06) or a parameter is set (e16s13).

## 17. Acceptance
- ff-core unit tests:
  - A CLAP insert round-trips through save and open with its state bytes unchanged.
  - A song without CLAP inserts saves byte-identical to before this change.
  - An empty `clap_id` and oversized state are rejected.
  - `ClapSound` keeps the e15s03 revision rules for instruments, so the existing instrument capture tests pass.
- `crates/ff-cli/tests/inserts.rs`, using the fixture:
  - `-p` `track insert add t1 clap --plugin ff.effect` replies `i1`, `track insert list --json` shows `plugin` and `state_bytes`, and bypass, move, remove, undo and redo work in a `--no-audio` session.
  - The errors `missing_plugin`, `unexpected_plugin`, `clap_effect_not_found` (for `ff.fixture`) and `wrong_insert_kind` are returned.
- `crates/ff-engine/tests/plugin_state.rs` passes unchanged.
- The commands snapshot is reviewed. commands.md documents `--plugin`, sound-and-mix.md gains a "CLAP effects" section that shows the insert example, and the skill tests pass.
