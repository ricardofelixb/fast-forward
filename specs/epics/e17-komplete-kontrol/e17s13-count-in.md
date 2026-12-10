# e17s13: Count-in before recording

## Requirements
MODIFIED: **Before:** `record` while stopped starts playback and capture at once: the audio thread handles `Message::Record(true, _)` by syncing the click, restarting audio, sending `TransportCommand::Play` and setting `capture.active` (crates/ff-engine/src/live.rs:355–367). There is no count-in anywhere. **After:** a live-only count-in plays one bar of click before a take that starts from stop, and SHIFT+REC toggles it.

- Session commands `count-in on` and `count-in off` (registry kind Session, beside `click on` and `click off`, crates/ff-core/src/registry.rs:820–821), live only like the click: not saved, not undoable, and needing a running app. `Status` gains `count_in: bool` (`#[serde(default)]`).
- `EngineInput::count_in(&mut self, on: bool)` pushes a message like `click` (live.rs:863). In the audio thread, when the count-in is on and `Record(true)` arrives while stopped, the engine enters a count-in of four beats (one 4/4 bar; the project has no time signature) at the current tempo: the click sounds on each beat whether or not the click is on, the song position stays where it is, song audio stays silent, and live MIDI input still sounds. After the fourth beat it plays and starts capture as today, at the held position. Notes played during the count-in are heard but not recorded.
- `stop` during the count-in cancels it: no take is created and the position is unchanged. `record` during the count-in also cancels it, like stopping a take that has no notes.
- When the transport is already playing, `record` starts capture at once, as today.
- `Status.recording` is true from the start of the count-in, and `transport.playing` stays false until it ends, so clients can tell the two apart.
- The audio thread stays allocation-free; the count-in reuses `Click` (crates/ff-engine/src/click.rs) with its own beat counter.
- Controller: SHIFT+REC sends `count-in on` or `count-in off` from `Status.count_in` and shows `Count-in on` or `Count-in off` for one second. While counting in, the REC LED blinks: bright on each counted beat, dim between them.
- Skill: `@ count-in on` and `@ count-in off` in commands.md's "Keyboard and capture" section, and one sentence there on when to use it; commands.md must stay within its 200-line budget (crates/ff-cli/src/skill/gate.rs:202), so free lines elsewhere in the file.

Reason for Depth: the count-in lives in the audio thread because only it knows the exact frame where the bar ends; a timer on the owner thread would start the take late by up to one buffer plus scheduling delay.

Impact: `crates/ff-core/src/registry.rs` (two commands, Session classification at :1284–1285); `crates/ff-engine/src/live.rs` (message, `Record` handling at 355–367, click render), `crates/ff-engine/src/click.rs`, `crates/ff-engine/src/session.rs` (dispatch beside ClickOn/ClickOff at :675–676, `Status`), `crates/ff-engine/src/controller/bindings.rs`; ff-cli output, commands snapshots, crates/ff-cli/skill/references/commands.md. Dependents: `record` and `stop` clients (CLI, window transport bar, controller); `Status` readers. Test gap: no test checks what the click renders before a take, or that the audio path stays allocation-free during a take start (crates/ff-engine/tests/realtime.rs covers playback).

Accepted limits: The count-in is always one bar of four beats; there is no length setting and no time signature. It is not saved with the song. It does not apply when recording starts during playback.

## 17. Acceptance
- New `crates/ff-engine/tests/count_in.rs` with simulated output: with the count-in on, `record` from stop renders four clicks one beat apart while the position stays at its start, then playback starts at that position and the take captures a note played after the fourth beat; a note sent during the count-in sounds but is not in the take; `stop` during the count-in leaves no take and the position unchanged; with the count-in off, `record` starts at once as before; `record` while playing starts capture at once.
- `crates/ff-engine/tests/realtime.rs` gains a count-in take start with no allocation in the audio callback; `crates/ff-engine/tests/click.rs` and `crates/ff-engine/tests/midi_record.rs` pass.
- `crates/ff-engine/tests/controller_buttons.rs`: SHIFT+REC toggles `count_in`.
- `crates/ff-cli/tests/midi.rs`: `commands --json` lists `count-in on` and `count-in off` with kind `session` and `needs_app: true`, like `click on`; in its `serve --no-audio --no-midi` session, `count-in on` then `status --json` shows `count_in: true`, and `record` then `stop` still leave the session stopped. Commands snapshots reviewed; skill tests pass.
