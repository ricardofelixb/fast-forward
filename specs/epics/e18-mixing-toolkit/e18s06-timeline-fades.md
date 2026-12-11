# e18s06: Edit fades and crossfades on the timeline

## Requirements
MODIFIED: **Before:** the timeline draws an audio clip's waveform (`Waveform::draw`, crates/ff-ui/src/timeline/audio.rs:70) and edits gain with G and Ctrl+Up/Down, start with Alt+Shift+Left/Right, and length by dragging an edge (crates/ff-ui/src/timeline/input.rs:457/:474), but after e18s05 nothing in the window shows or edits fades. **After:** fades and crossfades are drawn on audio clips and edited with keys and handles, each edit an undoable command.

- Keys (crates/ff-ui/src/keys.rs, `Shortcut` enum :386–401 and `TimelineBinding` list :455–490): F → `Shortcut::AudioFade` opens the prompt with `audio fade cN --in X --out Y --curve Z` prefilled from the selected audio clip, like G does for gain (input.rs:339–352); Shift+F → `Shortcut::AudioCrossfade` opens `audio crossfade cN X`. Both list their command names (`&["audio fade"]`, `&["audio crossfade"]`) so `shortcut_commands()` and the help overlay include them. On a note clip both do nothing, as G does today (`clip.audio().map(…)`, input.rs:339–346).
- Handles: an audio clip wide enough (at least 24 pixels) shows a small square handle at its top-left and top-right corners. Dragging the top-left handle right sets `fade_in` and the top-right handle left sets `fade_out`, snapped to the timeline grid unless Alt is held (as clip moves do), clamped so the two fades fit the clip; the drag previews and sends one `audio fade cN --in X` or `--out Y` on release (one undo step). Handle hover shows `CursorIcon::ResizeHorizontal` and an accessible name "Fade in handle" / "Fade out handle".
- Drawing: the fade in and fade out are drawn as the curve's gain line from the clip's corner to full height in the clip's text colour, and the waveform beneath scales by the same gain (`Waveform::draw` takes a gain function). An active crossfade draws a shaded band across the joint, half on each clip, with both curves crossing; an inactive stored crossfade draws nothing.
- The audio inspector (crates/ff-ui/src/patch_panel.rs:458) shows fade in, fade out, curve and crossfade as read-only lines under gain and offset, so the sidebar matches the clip.
- No new command, parameter or reply field: the skill does not change.

Reason for Depth: none; the story adds a shortcut pair, two drag handles and drawing within existing timeline structures.

Dependencies: [OK] e18s05 (fade fields and commands). No new crates.

Impact: crates/ff-ui/src/keys.rs, crates/ff-ui/src/timeline/input.rs (:339–352 prompts, edge drags :457–474), crates/ff-ui/src/timeline/audio.rs (`Waveform::draw` :70), crates/ff-ui/src/timeline/clip_paint.rs (:62 `draw`), crates/ff-ui/src/patch_panel.rs (:458), new tools/shot/audio-fades.scene; ~360 changed lines. Dependents: help overlay text (crates/ff-ui/src/keys/help.rs, tools/shot/timeline-help.scene picture), timeline tests that assert `shortcut_commands()` (crates/ff-ui/tests/timeline_keys.rs:86, shell.rs:440), edge-drag tests (crates/ff-ui/tests/timeline_audio.rs `left_edge_drags_preview_then_trim`). Test gap: no timeline test covers a drag that edits something other than position or length.

Accepted limits: The curve and crossfade length are edited through the prompt, not by dragging. Handles are hidden on clips narrower than 24 pixels; zoom in or use F there.

## 17. Acceptance
- crates/ff-ui/tests/timeline_keys.rs: `shortcut_commands()` contains "audio fade" and "audio crossfade"; F on a selected audio clip opens the prompt with `audio fade c2 --in 0 --out 0 --curve equal_power`; Shift+F opens `audio crossfade c2 0`; F on a note clip leaves the prompt closed.
- crates/ff-ui/tests/timeline_audio.rs: dragging the fade-in handle two beats right and releasing stores `fade_in` 2 in one undo step, and `undo` restores 0; the left edge drag still trims (`left_edge_drags_preview_then_trim` passes); the inspector shows the fade lines.
- crates/ff-ui/tests/timeline_mouse.rs passes unchanged.
- New tools/shot/audio-fades.scene (modelled on tools/shot/audio-inspector.scene: render phrase.wav, import it twice as butting clips on an audio track, `ff audio fade c2 --in 1 --out 2`, `ff audio crossfade c3 1`, select, `expect has accent`); `bash tools/shot.sh audio-fades` writes target/shots/audio-fades-dark.png and target/shots/audio-fades-light.png, and both are looked at; `bash tools/shot.sh timeline-help` still renders.
