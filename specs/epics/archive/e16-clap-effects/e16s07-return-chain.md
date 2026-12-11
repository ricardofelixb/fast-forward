# e16s07: Add, bypass and move effects in a return's chain, including CLAP effects

## Requirements
MODIFIED: **Before:** `Return.effects` is a `Vec<Block>` of built-in track effects (drive, delay, reverb, chorus) (`crates/ff-core/src/model/returns.rs:18–25`). `return effect add | remove | set` exist (`crates/ff-core/src/registry.rs:732–745`), but return effects can't be bypassed or reordered. **After:**

- `Return.effects` becomes `Vec<ReturnEffect>`, with `ReturnEffect::Native { block: Block, bypassed: bool }` and `ReturnEffect::Clap { id: String, bypassed: bool, sound: ClapSound }`, using the `ClapSound` from e16s03. A native effect serialises exactly as today, with `"bypassed": true` written only while it is bypassed, so existing songs save byte-identical. A CLAP effect serialises as `{"id": "i5", "kind": "clap", "bypassed": false, "clap_id": "…", "state": "<base64>"}`. `ReturnEffect` exposes `id()`, `bypassed()`, `block() -> Option<&Block>` and `clap() -> Option<&ClapSound>`.
- `return effect add <return> clap --plugin <id>` appends a CLAP effect. Its ID comes from the project-wide insert counter (`next_id.insert`, `crates/ff-core/src/model/document.rs:166`), so every CLAP effect ID in the song is unique and can name a plugin target. `--id` together with `clap` fails with `clap_effect_id`. `missing_plugin`, `unexpected_plugin` and `clap_effect_not_found` behave as in e16s03, live and with `-p`.
- New `return effect bypass <return> <effect> <on|off>` and `return effect move <return> <effect> <position>` work on every return effect, built-in or CLAP, with the arguments of `track insert bypass` and `track insert move`. `return effect set` on a CLAP effect fails with `not_native_effect`, and its hint points to `plugin param set` (e16s13).
- `mixer --json` (`crates/ff-engine/src/query.rs:92–104`) shows a CLAP return effect as `{"id", "kind": "clap", "bypassed", "plugin", "state_bytes"}`, never the base64 blob, and the text table (`crates/ff-cli/src/output.rs:970`) marks bypassed effects. `state --json` keeps the file shape.
- File validation rejects duplicate effect IDs, an empty `clap_id` and oversized state, as for inserts. A CLAP effect ID that duplicates a track insert ID is rejected with a file error.
- DSP: a bypassed built-in return effect passes audio straight through. Until e16s08, a CLAP return effect passes audio unchanged, both offline and live. `same_blocks` (`crates/ff-dsp/src/mixer.rs:1349`) compares IDs, kinds and bypass, and the existing parameter diff (1377) skips CLAP effects.
- `return add --effect` still accepts built-in kinds only.

Reason for Depth: one `ReturnEffect` type with bypass for every kind gives the return panel (e16s12) one list to draw. A CLAP-only bypass would make built-in and plugin rows behave differently.

Dependencies: [OK] e16s03's `ClapSound` and plugin checks.

Impact: `crates/ff-core/src/model/returns.rs` (`Return`, `new_effect`, `normalize`, `add_effect`, `set_effect`, new bypass and move), `crates/ff-core/src/model/document.rs:658–671`, `crates/ff-core/src/registry.rs` (`ReturnEffectAdd` gains `plugin`, plus two new commands), `crates/ff-dsp/src/returns.rs:30–42` (`ReturnMixer::new` skips bypassed and CLAP effects), `crates/ff-dsp/src/mixer.rs:1340–1380`, `crates/ff-engine/src/query.rs:92–104`, `crates/ff-cli/src/output.rs:970`, `crates/ff-ui/src/mixer_view/controls.rs:31–34` (compile only). Tests that depend on it: `crates/ff-core/tests/returns.rs` (119–205 read `effects()[n].value`), `crates/ff-dsp/tests/returns.rs`, `crates/ff-engine/tests/live_returns.rs`, `crates/ff-ui/tests/mixer_keys.rs:220`, `crates/ff-cli/tests/returns.rs`, `crates/ff-cli/tests/mixer.rs`, the commands snapshots. Test gap: no test bypasses or reorders a return effect. About 420 authored lines.

Accepted limits: `return add --effect` can't start a return with a CLAP effect; add it with `return effect add` afterwards. Until e16s08, CLAP return effects are silent pass-throughs.

## 17. Acceptance
- `crates/ff-core/tests/returns.rs`:
  - A return with a bypassed reverb and a CLAP effect round-trips through save and open.
  - A song without either saves byte-identical.
  - The CLAP effect gets the next insert ID after the track inserts, and a file with a CLAP return effect ID equal to a track insert ID is rejected.
  - `return effect move` and `bypass` are undoable.
- `crates/ff-dsp/tests/returns.rs`: a bypassed delay on a return renders the dry return signal.
- `crates/ff-cli/tests/returns.rs`: with `-p` and in a `--no-audio` session:
  - `return effect add r1 clap --plugin ff.effect` replies the new ID.
  - `mixer --json` shows `plugin` and `state_bytes`.
  - `return effect bypass r1 reverb1 on`, `return effect move r1 i1 1`, undo and redo work.
  - `clap_effect_id`, `not_native_effect` and `clap_effect_not_found` are returned.
- `crates/ff-engine/tests/live_returns.rs` and `crates/ff-ui/tests/mixer_keys.rs` pass after the accessor change.
- The commands snapshot is reviewed. commands.md lists the new commands, sound-and-mix.md shows the return example, and the skill tests pass.
