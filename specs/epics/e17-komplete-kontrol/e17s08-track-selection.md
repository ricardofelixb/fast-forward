# e17s08: Select tracks, mute and solo, and switch knobs to MIDI

## Requirements
ADDED: **After:** the 4-D encoder and the TRACK, SHIFT+M, SHIFT+S, PLUG-IN and SHIFT+PLUG-IN buttons choose and control the selected track, which is the armed note track (decision m00213).

- Encoder turn: each step arms the next (clockwise) or previous note track in track order with `TrackArm` (crates/ff-core/src/registry.rs:791), skipping audio tracks and stopping at the ends. With no armed track, the first step arms the first note track. The screen title follows.
- 4-D Up and Down pushes select the previous and next note track the same way when no window is attached; e17s12 routes them to the window when one is. Left, Right and Press do nothing headless.
- TRACK toggles a track view on the screen: up to four note tracks around the selection, one per line, with a marker on the selected one and `M` or `S` when muted or soloed. Turning the encoder moves the selection in this view; TRACK again, a knob touch or 5 s without input returns to the knob page.
- SHIFT+PageLeft (M) toggles mute of the selected track (`TrackMute { track, on: Some(!muted) }`) and SHIFT+PageRight (S) toggles solo (`TrackSolo`), each one undo step. Without SHIFT the buttons page knobs (e17s09).
- LEDs: M is bright when the selected track is muted and dim otherwise; S likewise for solo. TRACK is dim, bright while the track view is shown.
- PLUG-IN on a track with a CLAP instrument (`TrackPlugin`) sends `PluginShow { track }`; an error reply is shown as a one-second message. On a built-in patch it shows `No plugin editor` until e17s12 opens the patch panel there.
- SHIFT+PLUG-IN toggles the knobs between host mode and MIDI mode: in MIDI mode the controller writes `midi_mode()`, ignores knob reports, shows `Knobs send MIDI` and lights PLUG-IN bright; again writes `host_mode()` and returns to the page. A reconnect starts in host mode. Fast Forward's MIDI input still drops CC messages (crates/ff-engine/src/midi.rs:131–142), so MIDI mode is for other applications reading the port.
- The selected track's mute and solo state, names and kinds come from `SessionHandle::snapshot()` (crates/ff-engine/src/session.rs:1231), refreshed when `revision` changes.

Reason for Depth: selection reuses arming, so the GUI, `track arm` and the keyboard agree on one selected track without new session state.

Impact: `crates/ff-engine/src/controller/bindings.rs`, `controller/display.rs` (track view), LED state. Dependents: the GUI arms with the selection (crates/ff-ui/src/app.rs:1550–1596 `selected_index`), so encoder turns move the window's selection too. Test gap: no test arms tracks from a non-GUI in-process client.

Accepted limits: Audio tracks cannot be selected from the keyboard, since arming applies to note tracks only (crates/ff-engine/src/live.rs:1097–1116). The track view shows four tracks at a time.

## 17. Acceptance
- New `crates/ff-engine/tests/controller_tracks.rs` with three note tracks and one audio track: two encoder steps clockwise arm the third note track, skipping the audio track, and further steps stay there; counter-clockwise steps go back; Up and Down pushes move the selection headless; SHIFT+M mutes and unmutes the selected track and `undo` reverts it; SHIFT+S solos it; the M and S LED levels follow, including after `track mute` from another caller; TRACK shows the track view frame and a knob touch returns to the page frame; PLUG-IN on a CLAP track issues `PluginShow` (in a session without audio its `clap_editor_no_live_instance` error reaches the screen as a message, as in crates/ff-engine/tests/plugin_show.rs) and on a built-in patch shows `No plugin editor`; SHIFT+PLUG-IN writes `midi_mode()` and ignores knob turns until pressed again, which writes `host_mode()`.
- `crates/ff-engine/tests/controller_buttons.rs` still passes.
