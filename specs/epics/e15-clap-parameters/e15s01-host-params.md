# e15s01: Read parameters and edit state headlessly in ff-clap

## Requirements
ADDED: **After:** `ff-clap` exposes a plugin's parameters through the standard `clap.params` extension and can produce edited state bytes without a live instance. All clack types stay inside `ff-clap`.

- `Param { id: u32, name, module, min, max, default, value, text: Option<String>, flags: ParamFlags }` where `ParamFlags` holds `stepped, periodic, hidden, read_only, bypass, automatable, modulatable, is_enum, requires_process` from `ParamInfoFlags`. `text` comes from `value_to_text`; `None` when the plugin declines.
- `StateHandle::params(&self) -> Result<Vec<Param>, ClapError>` reads a prepared or live instance through a new owner message (`Message::Params(token, reply)` in `crates/ff-clap/src/owner.rs`). `count`, `get_info`, `get_value` and `value_to_text` are main-thread calls, so they run on the owner thread whether or not the instance is active.
- `describe_state(id: &str, state: Option<&[u8]>) -> Result<Vec<Param>, ClapError>` and `edit_state(id, state, Edit) -> Result<Edited, ClapError>` run on the owner thread on a headless, never-activated instance: instantiate from the cached `Catalog`, restore the state, read or edit, `state.save` and destroy. `Edit::Param { id, value: ParamValue::Plain(f64) | ParamValue::Text(String) }`. `Text` goes through `text_to_value`. Stepped values round to the nearest integer. The edit is one `CLAP_EVENT_PARAM_VALUE` passed to `params.flush` on the inactive main-thread handle (`clack_extensions::params::PluginParams::flush`). `Edited { bytes: Vec<u8>, param: Param }` reports the parameter after the edit, read back from the instance.
- `find_param(&[Param], key: &str) -> Result<&Param, ParamLookup>`: all digits means a parameter ID; otherwise a case-insensitive exact match on `name`, then on `module/name`. `ParamLookup::NotUnique(Vec<String>)` lists every matching `module/name`; `ParamLookup::Unknown` otherwise.
- New `ClapError` variants: `NoParams` (no `clap.params`), `UnknownParam(u32)`, `ParamRange { min, max }`, `ParamText` (`text_to_value` refused), `ReadOnly(u32)`.
- Fixture: keep ID 0 `Gain` (stepped, not automatable). Add ID 1 `Level` in module `Amp`, automatable, range 0..1, default 1, text `{:.2}`. Level scales the fixture's output, and the inactive `flush` applies `Gain` and `Level` value events. Append Level to the fixture state. The existing 4-byte state `[0, 255, 128, gain]` still loads, with Level 1. Add a fixture descriptor without `clap.params` if none exists, so `NoParams` can be tested.

Reason for Depth: `Param`, `Edit` and `find_param` are the single boundary every later story uses (CLI, automation descriptors, UI). Keeping clack's `ParamInfo` and event types behind it keeps the engine, DSP and core crates free of plugin ABI types and keeps unsafe review in one crate.

[OK] clack-extensions 0.2.0 `params` feature is already enabled; no new dependency.

Impact: `crates/ff-clap/src/lib.rs` exports and `ClapError`; `owner.rs` (`Message`, `serve`, `activate`) gains the Params and edit messages; `state.rs` (`StateHandle`) gains `params`; `host.rs` `HostParams::rescan` already marks state dirty and needs no change. Fixture files `src/discovery/fixture.rs`, `fixture/gate.rs` and `gate/edit.rs` change. Dependents in ff-dsp and ff-engine compile unchanged. Test gap: the fixture has one stepped, non-automatable parameter and no test reads parameter info, converts text or flushes an inactive instance. About 380 authored lines.

Accepted limits: Every headless call instantiates the plugin again, which can take hundreds of milliseconds for Diva and holds the owner thread, so an open editor's timers pause for that time. Parameters flagged `requires_process` are still set through the inactive `flush`, which the CLAP spec allows for an inactive plugin. No cache of parameter lists yet.

## 17. Acceptance
In the new `crates/ff-clap/tests/params.rs` (feature `test-synth`):
- `describe_state("ff.fixture", None)` returns exactly Gain and Level with their IDs, modules, ranges, defaults, values, texts and flags.
- `edit_state` with a plain value and with text `"0.25"` returns bytes whose `describe_state` reports Level 0.25 and text `0.25`. A Gain of 3.6 rounds to 4. Out-of-range values, unknown IDs, refused text and a read-only parameter each return their own error. A descriptor without `clap.params` returns `NoParams`.
- The old 4-byte fixture state restores Gain and reports Level 1.
- A rendered note with Level 0.25 has about a quarter of the peak of the default.
- `StateHandle::params` on a prepared instrument reports the restored values.
- Unit tests for `find_param` cover ID, case-insensitive name, `module/name`, a not-unique name listing both candidates, and unknown keys.
- `headless_note` and `host_events` still pass, and `bash tools/check.sh unsafe` passes with no new unsafe call site.
