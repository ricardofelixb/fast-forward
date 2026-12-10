# e17s06: One undo step per knob turn and tap-tempo run

## Requirements
MODIFIED: **Before:** every committed edit is its own undo step (`Document::commit_edit`, crates/ff-core/src/model/document.rs:343, pushes the previous project and clears redo). The GUI avoids floods by sending only the released value of a drag (crates/ff-ui/src/patch_panel/effects.rs:379), but a hardware knob has no release value, and nothing merges edits. **After:** edits that belong to one gesture make one undo step, and the TEMPO button sets the tempo by tapping.

- ff-core: `pub struct GestureId(pub u64)`. `Document` records the gesture of its last commit. `execute_gesture(&mut self, request, gesture: GestureId)` applies the request like `execute` but, when the previous commit carried the same gesture and no other commit, undo or redo happened since, it replaces the project without pushing another undo entry; the undo entry before the gesture stays, so one `undo` restores the state before the gesture. `revision` still increments on each commit so clients see every change. Any other commit, `undo` or `redo` clears the recorded gesture. Failed edits change nothing.
- ff-engine: `SessionHandle::execute_gesture(&self, request: Request, gesture: GestureId) -> Reply`, for in-process callers only (not on IPC). Requests that are not Edit commands are refused with `gesture_edit_only`. The controller allocates ids from a counter.
- crates/ff-engine/src/controller/tap.rs: `pub struct TapTempo` with `tap(&mut self, now: Instant) -> Option<f64>`. Taps no more than 2 s apart form a run; the first tap of a run returns `None`; later taps return `60 / mean(last ≤4 intervals)` rounded to 0.1 BPM and clamped to the `TEMPO` range (crates/ff-core/src/registry.rs:1058). Time comes from the caller.
- Binding: TEMPO feeds `TapTempo` and sends `TempoSet { bpm }` in one gesture per run; the screen shows the message `Tempo` with the BPM for one second. The TEMPO LED is dim, and bright while pressed.

Decision: merge in `Document` instead of buffering in the controller, so the session, other clients and the screen see every value while the undo history stays one step per gesture (decision m00213). Rejected: committing only at the end of a gesture, which would hide intermediate values from other clients and lose the change if Fast Forward quits mid-turn.

Reason for Depth: `GestureId` is opaque so callers cannot merge into an unrelated step; the `TapTempo` clock is injected so tests need no sleeps.

Impact: `crates/ff-core/src/model/document.rs` (`commit_edit` 343–347, `undo` 314, `redo` 327, `execute_batch` 247); `crates/ff-engine/src/session.rs` (`execute` 1120 beside the new method; the owner-thread request type gains the gesture); `crates/ff-engine/src/controller/{tap,bindings}.rs`. Dependents: every client of undo (`fast-forward undo` and the GUI), and `capture_clap_state`, which rewrites history entries and must keep the merged entry. e15s03 also edits `document.rs`; rebase onto it if it lands first. Test gap: no test covers merged or coalesced undo steps.

Accepted limits: A gesture merges only while nothing else commits between its edits; an edit from another client splits it into two undo steps. Tap tempo assumes quarter-note taps.

## 17. Acceptance
- `crates/ff-core/tests/undo.rs`: three `TrackVolume` edits in one gesture then `undo` restore the volume before the first; revision rose by three; an edit with another gesture, an `undo` or a plain edit between two gesture edits splits them into two steps; a failed edit in a gesture leaves history unchanged; `redo` after undoing a gesture restores its last value.
- New `crates/ff-engine/tests/controller_gestures.rs`: `execute_gesture` with a Session command returns `gesture_edit_only`; `TapTempo` gives `None` for the first tap, 120.0 for taps 0.5 s apart, uses only the last four intervals, starts a new run after a 2.5 s gap, and clamps to the tempo range; four TEMPO presses synthesized with `ff_kontrol::encode` through the controller set the tempo, and one `undo` restores the original tempo.
- `crates/ff-engine/tests/session.rs` passes.
