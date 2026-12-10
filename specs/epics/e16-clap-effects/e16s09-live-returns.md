# e16s09: Hear CLAP return effects live and keep their state

## Requirements
MODIFIED: **Before:** `return_changes` (`crates/ff-dsp/src/mixer.rs:1333–1380`) keeps a return's `ReturnMixer` only when its effect IDs and kinds are unchanged (`same_blocks`). Any other edit sends `Change::Returns(ReturnLayout)` with a new `ReturnMixer`, which drops the old effects and their tails. Live CLAP return effects are not prepared, and the e16s06 plugin registry covers instruments and inserts only. **After:**

- Live preparation of a new or changed return (`ReturnMixer` for the live mixer, prepared on the session thread) activates a live CLAP instance for each CLAP effect with no running instance of the same assignment and revision in the old return. Otherwise it leaves a placeholder. On the audio thread, `change_return_layout` (788) moves the running `ClapSlot`s, buffers included, from the old `ReturnMixer` into the new one, matched by effect ID, assignment and revision, without allocating. Adding, removing, bypassing or moving another effect, and return volume, pan, mute and send edits, keep the CLAP instance and its tail. Replaced instances are retired and disposed off the audio thread, as in e16s05.
- CLAP return effects run while playing and stopped, and transport stop and seek don't reset them. Activation failures pass audio through and are reported under the effect ID in `status`.
- The e16s06 registry also covers CLAP return effects by effect ID. Save captures them, `dirty` sees editor changes, and `return effect remove` and `return remove` capture the instances first, so undo restores their state. Undo and redo across revisions load state through `Message::Load`.
- One uninterrupted live pass of a song with a CLAP return effect is sample-identical to its offline render (e16s08).

Reason for Depth: carrying slots by ID, assignment and revision is the insert rule from e16s05 applied to returns, so live edits behave the same in both chains.

Dependencies: [OK] e16s06's registry and e16s08's return stages.

Impact: `crates/ff-dsp/src/mixer.rs` (`return_changes`, `ReturnLayout` at 271, `change_return_layout`, `Retired`), `crates/ff-dsp/src/returns.rs` (live constructor and carry), `crates/ff-engine/src/live.rs` (`Plugins` iteration over returns), `crates/ff-engine/src/session.rs` (detaching captures for `return effect remove` and `return remove`). Tests that depend on it: `crates/ff-engine/tests/live_returns.rs`, `crates/ff-engine/tests/realtime.rs`, `crates/ff-engine/tests/live_effects.rs`, `crates/ff-dsp/tests/returns.rs`. Test gap: no live test keeps a return effect's tail across an edit to the same return. About 380 authored lines.

Accepted limits: Built-in return effects still restart when their return's effect list changes, as they do today. Only CLAP slots are carried.

## 17. Acceptance
- `crates/ff-engine/tests/live_effects.rs`, in a device-free engine:
  - A live pass with `ff.effect` on `r1` matches the offline render.
  - After stop, the echoes keep ringing.
  - Adding a delay before the CLAP effect, bypassing it and moving it keep the same `StateHandle`.
  - `fixture_edit_feedback` then save and reopen restores Feedback.
  - `return remove r1` then undo restores the edited state.
  - A missing descriptor passes audio through and reports the error under the effect ID.
- `crates/ff-engine/tests/realtime.rs`: playing, stopping, and moving and bypassing a CLAP return effect allocate nothing on the audio thread.
- `crates/ff-engine/tests/live_returns.rs` passes unchanged.
