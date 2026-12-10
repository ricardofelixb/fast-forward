# e17s05: Run the keyboard from live sessions

## Requirements
MODIFIED: **Before:** a live session reads keys from MIDI ports only. `Ports::refresh` (crates/ff-engine/src/midi/ports.rs:64–109) drops vanished ports every 100 ms but connects new ones only on `midi rescan`, so a keyboard plugged in after start plays nothing until then. `Status` (crates/ff-engine/src/session.rs:39) has no controller field. **After:** `serve` and the window run a controller thread that finds a supported keyboard, drives it while it is connected, and reports its state.

- New `crates/ff-engine/src/controller.rs` with `controller/device.rs` and `controller/display.rs`. `pub struct Controller` is started with `Controller::start(session: SessionHandle, options: ControllerOptions) -> Controller` and stops on drop. `ControllerOptions { sys_root, dev_root }` defaults to `/sys` and `/dev`.
- The thread `ff-controller` waits in a mio `Poll` on the device fd (`SourceFd`) and a `Waker`, with a timeout for the next deadline. While no device is open it calls `ff_kontrol::find` once a second; the first discovery runs before `start` returns, so the state is known at once.
- On finding a device it opens the node for reading and writing and takes `File::try_lock()`; a node locked by another Fast Forward session reports `busy`. It then writes `host_mode()`, the LED report and the first screen, and requests `Command::MidiConnect { port: found.product }` through the session so the keys play when the keyboard is plugged in after start (errors are ignored; the port may already be connected).
- Each readable event reads one report into the e17s03 `Decoder` and hands events to `controller/bindings.rs`, which in this story tracks SHIFT only. Later stories add actions there.
- The screen shows the knob page view for the selected track, which is the armed note track (`Status.armed`): its name as the title and `No knobs` until e17s09. The controller polls `SessionHandle::status()` at most ten times a second, redraws only when what it shows changes, and writes at most 20 frames a second.
- A read error or end of file closes the device and returns to discovery. On drop the thread writes `midi_mode()`, all LEDs off and a blank frame, closes the device and is joined.
- A `trait Device` with `read_report`, `write_report` and `AsRawFd`, implemented for the hidraw `File` and for `UnixDatagram`, is the test seam; `Controller::start_with_device(session, model, device)` skips discovery.
- `Status` gains `controller: ControllerStatus { state, model, verified, hint }` with `state` one of `disabled`, `absent`, `no_access`, `busy`, `connected`; `model` and `verified` are set when a device was found; `hint` is `Run fast-forward controller setup once.` for `no_access`. The thread publishes it through a shared slot on `SessionHandle` that `status()` reads. Sessions without a controller (`--no-midi`, tests) report `disabled`.
- crates/ff-cli/src/route.rs starts the controller after the session in the `serve` path (51–66) and in `start_window` (189–203) when `no_midi` is false, and keeps it until the session ends. When the first state is `no_access`, `serve` prints the hint once through ff-cli's output code. `-p` commands never start it, and `Session::start*` used by tests never does.
- ff-engine gains `ff-kontrol` and `mio` (os-poll, os-ext) from the workspace; run the `deny` and `shear` steps.
- Skill: the `controller` field and its states are described in crates/ff-cli/skill/references/session.md.

Reason for Depth: `Device` is the smallest seam that lets tests run the whole thread against a datagram socket with report boundaries, without hardware or sysfs.

Impact: new `crates/ff-engine/src/controller*.rs`; `crates/ff-engine/src/session.rs` (`Status`, `SessionHandle` slot, `status()` at 1301); `crates/ff-engine/src/lib.rs` exports; `crates/ff-cli/src/route.rs`; status output text and JSON; `crates/ff-cli/tests/live_session.rs` and any snapshot holding a status reply; `crates/ff-engine/tests/session.rs` status assertions; session.md. Dependents of `Status`: ff-ui reads it every frame (crates/ff-ui/src/app.rs:779 `status_line`), and IPC clients deserialize it, so the new field takes `#[serde(default)]`. Test gap: no thread in ff-engine reads a device other than audio and ALSA MIDI; nothing covers hotplug.

Accepted limits: If Fast Forward is killed or crashes, the knobs stay in HID mode until the keyboard is replugged or Fast Forward starts again. Only the first supported keyboard found is driven. Discovery polls once a second instead of listening to udev. `MidiConnect` uses the product name as a port-name fragment; a second keyboard of the same model would make it fail, which is ignored.

## 17. Acceptance
Hardware acceptance, including verification with a captured `idle.hex`, is deferred to e17s14. The runtime test uses a synthetic idle report for this story.

- New `crates/ff-engine/tests/controller_runtime.rs`, on a `--no-audio`-style session with a `UnixDatagram` pair: the first writes are `host_mode()`, an LED report and the screen reports of the page view titled with the armed track; `idle.hex` changes nothing in the session; arming another track redraws the title; closing the peer sets `controller.state` to `absent`; dropping the controller writes `midi_mode()`, LEDs off and a blank frame.
- Discovery through `ControllerOptions` on a temporary sysfs tree: a node with mode 000 gives `no_access` with the hint (skipped as root), a missing tree gives `absent`, and a second controller on the same node gives `busy`.
- `crates/ff-engine/tests/session.rs` and `crates/ff-cli/tests/live_session.rs` pass with `controller.state` `disabled` for test and `--no-midi` sessions; snapshots reviewed.
- Skill tests pass; `bash tools/check.sh deny shear` passes.
