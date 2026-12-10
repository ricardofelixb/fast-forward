# e17s07: Transport and edit buttons with LEDs

## Requirements
ADDED: **After:** the transport and edit buttons drive the live session through its existing commands, and their LEDs follow the session's state, whichever client changed it.

- `crates/ff-engine/src/controller/bindings.rs` gains a table from (button, SHIFT held) to an action, so later stories add rows instead of branches. Actions run on press; releases only end gestures and light changes.
- Bindings, each through `SessionHandle::execute` with the existing command:
  - PLAY: `Stop` when `transport.playing` (pause), otherwise `Play`. SHIFT+PLAY: `Seek` to the loop start when the loop is on, otherwise to beat 0, then `Play`.
  - REC: `Record`. A `no_record_track` error shows the message `Arm a note track` for one second.
  - STOP: `Stop`. The engine already pauses first and returns to the start on the second stop (crates/ff-engine/src/transport.rs:208–229).
  - LOOP: `LoopOff` when `transport.loop.on`, otherwise `LoopOn` (an undo step, like the command).
  - METRO: `ClickOff` when `click`, otherwise `ClickOn`.
  - UNDO: `Undo`; SHIFT+UNDO: `Redo`. Nothing to undo or redo shows `Nothing to undo` or `Nothing to redo`.
  - SCALE, ARP, IDEAS and SHIFT+QUANTIZE do nothing (scope); QUANTIZE is bound in e17s12.
- LEDs: a button with a function is dim; it is bright while its state is on: PLAY while playing, REC while recording, LOOP while the loop is on, METRO while the click is on, SHIFT while held. UNDO is dim when `undo_depth > 0` and off otherwise. Buttons without a function are off. The LED report is written only when a level changes, after button presses and after each status poll, so state changed by another client shows within 100 ms.
- The screen keeps its page view; messages replace it for one second.

Reason for Depth: one table keeps the button map reviewable against the NI manual mapping in scope.yaml.

Impact: `crates/ff-engine/src/controller/bindings.rs` and the LED state in `controller.rs`. Dependents: e17s08–e17s13 add rows to the table. Test gap: no test sends transport commands from a non-IPC client other than the GUI.

Accepted limits: SHIFT+PLAY restarts from the loop start when the loop is on, not from beat 0, so a looped section restarts where it plays. A button press while the session is busy waits for the owner thread like any client.

## 17. Acceptance
- New `crates/ff-engine/tests/controller_buttons.rs` with a `--no-audio` style session and synthesized reports: PLAY starts and a second PLAY pauses; SHIFT+PLAY seeks to 0 and plays, or to the loop start with the loop on; STOP twice returns to 0; LOOP toggles `loop.on` and `undo` reverts it; METRO toggles `click`; REC without an armed note track shows the message frame; UNDO and SHIFT+UNDO undo and redo a track volume change; SCALE, ARP, IDEAS and SHIFT+QUANTIZE change nothing.
- The LED report after each step has the expected levels, and a `Play` sent through `SessionHandle::execute` by another caller turns the PLAY LED bright after the next status poll.
- `crates/ff-engine/tests/transport.rs` passes.
