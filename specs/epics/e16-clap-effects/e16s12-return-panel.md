# e16s12: Edit a return's effects from the mixer

## Requirements
ADDED: **Before:** the mixer drawer (`crates/ff-ui/src/mixer_view.rs`) selects track, return and master strips (`Mixer.selected`) and edits volume, pan and mute. R adds a return with a reverb (`crates/ff-ui/src/mixer_view/controls.rs:31–34`). The window has no view of a return's effects, and the right panel (`crates/ff-ui/src/app.rs:470–500`) always shows the armed track's inserts and sound. **After:**

- While the mixer drawer is open and its selected strip is a return, the right panel shows a new `ReturnEffectsPanel` (`crates/ff-ui/src/patch_panel/return_effects.rs`) for that return instead of the track's inserts and sound. Selecting a track or master strip, or closing the mixer, brings back the track view. `Mixer` exposes the selected return ID for this.
- The panel has the heading "Return effects", the return's name, and the chain as rows "N. Reverb", "N. Delay", "N. <plugin name>" (or the descriptor ID when the plugin isn't installed), with " · bypassed" as for inserts. "No effects" shows for an empty chain.
- "Add effect…" opens the panel's `Dropdown` with the built-in return effects (Drive, Delay, Reverb, Chorus), then the installed CLAP effects from the e16s11 effect catalog under a "Plugins" label. A built-in choice sends `ReturnEffectAdd { kind }`. A CLAP choice sends `ReturnEffectAdd { kind: "clap", plugin }`. The new effect is selected.
- The selected row has the actions Bypass (on or off), Move up, Move down and Remove, through `return effect bypass`, `return effect move` and `return effect remove`. A CLAP effect also shows "Open editor", which sends `Edit::OpenPlugin` with the effect ID as its target, and the missing-plugin guidance from e16s11 when it isn't installed. Built-in effect settings stay in `return effect set`, so the panel shows no parameter controls.
- Alt+E with a return selected in the mixer focuses this panel and opens the right panel if it's hidden, as `focus_effects` (`crates/ff-ui/src/app.rs:997`) does for inserts. Tab, arrows, Enter and Escape follow the inserts panel. The help overlay's Alt+E text reads "Focus track or return effects".
- New shot scene `tools/shot/return-effects.scene` shows a song with a return holding a reverb and `ff.effect`, the mixer open with the return selected, and the panel focused. `tools/shot.sh` installs the CLAP fixture for it.

Reason for Depth: the panel reuses the inserts panel's `Dropdown`, row style and action set over e16s07's `ReturnEffect` list, so returns gain a chain editor without a second widget set.

Dependencies: [OK] e16s07's return commands, e16s10's plugin targets, e16s11's effect catalog.

Impact: new `crates/ff-ui/src/patch_panel/return_effects.rs`; `crates/ff-ui/src/patch_panel.rs` (module declaration); `crates/ff-ui/src/app.rs` (right panel choice, `focus_effects`, `Edit::OpenPlugin` handling), `crates/ff-ui/src/mixer_view.rs` (selected return accessor), `crates/ff-ui/src/keys.rs:258` (help text), `tools/shot.sh`, new scene. Tests that depend on it: `crates/ff-ui/tests/mixer_keys.rs` (208, return selection), `crates/ff-ui/tests/mixer_mouse.rs`, `crates/ff-ui/tests/track_effects.rs` (the track panel must come back). Test gap: nothing in the UI shows or edits return effects. About 420 authored lines.

Accepted limits: Built-in return effect parameters are still set only with `return effect set`; the panel offers add, bypass, move, remove and the CLAP editor. Mixer automation for returns stays out of scope.

## 17. Acceptance
- New `crates/ff-ui/tests/return_effects.rs`, with the fixture installed:
  - With the mixer open and `r1` selected, the right panel shows "Return effects" with "1. Reverb".
  - "Add effect…" lists Drive, Delay, Reverb and Chorus, then "Fixture Effect" under "Plugins", and choosing it adds a CLAP effect with an insert-counter ID.
  - Bypass, Move up and Remove issue the matching commands, and undo restores the chain.
  - "Open editor" issues `plugin show <id>`.
  - Selecting `t1` brings back the track inserts panel.
  - Keyboard: X, arrow to `r1`, Alt+E, Tab to "Add effect…", Enter, arrows and Enter adds a delay.
- `crates/ff-ui/tests/mixer_keys.rs`, `mixer_mouse.rs` and `track_effects.rs` pass.
- `bash tools/shot.sh return-effects` and `bash tools/shot.sh master` produce both theme pictures, and both are looked at.
