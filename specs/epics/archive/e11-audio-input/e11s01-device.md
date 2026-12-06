# e11s01: Select a pinned input and read channel peaks

## 1. Story

In a live session use `ff input list`, `ff input select <device-id>`, `ff input off`, `ff input status`, with text and `--json`. Device control is live-only, not undoable or batchable, never dirties the project. Every session starts Off. Status includes selected identity, state (off/active/lost/error), reason, stream configuration and one peak dBFS per 1-based channel. Report no level as null; distinguish active silence from unavailable by state. `ff status` exposes the input summary; keep existing output fields.

8 BCPs. P0. One PR. Dependencies: none.

Accepted limits: Device choice lasts for the session; no OS preference or hotplug auto-reconnect.

## 3. Context and dependents

`crates/ff-engine/src/audio.rs` opens default output with host fallback; keep that policy output-only. Session owns the stream, engine, MIDI and status subscriptions; callers include IPC, CLI status and Settings. Keep output running after input errors and keep input independent of transport. Session's `--no-audio` path must make zero input backend calls. `crates/ff-core/src/registry.rs`, CLI parser, router and output code share help/JSON command contracts. MeterBank is post-mix; do not write capture peaks there. Untested in the impact map: exact-ID capture, callback loss while stopped, permission denial and no-implicit-open across live clients. Add a narrow injectable inventory/open seam: it tests actual session/command transitions without touching devices.

[OK] Workspace CPAL 0.18.2, verified against shipped `src/traits.rs`, `lib.rs`, `error.rs` ([versioned docs](https://docs.rs/cpal/0.18.2/cpal/traits/index.html)). `HostTrait::input_devices()` returns a fallible iterator result; `DeviceTrait::id()` returns `Result<DeviceId, Error>`; `HostTrait::device_by_id(&DeviceId)` returns `Option<Device>`. Use host-qualified ID, never display text, index or default-input handle. Exclude default-following aliases and devices whose pinned identity cannot be established. Sort by host/ID, preserve duplicate names. Enumerate on request, not every repaint. Report inventory failures distinctly from an empty inventory.

`default_input_config()` returns `SupportedStreamConfig` with channels, sample rate and format. Build the concrete input stream with that supported config by value; `play()` starts it. Report the successful capture config, not output Hz or a guessed buffer length. Dispatch conversion by format (at least F32, I16, U16; explicitly reject unsupported formats). Use callback slice length for frames. CPAL `DeviceChanged` can mean automatic reroute on default handles; `DeviceNotAvailable`, `StreamInvalidated`, permission/build/play failure must not trigger fallback. Error callback only signals invalidation/counters; session closes on control thread. Treat uncertain route as lost. Xrun means a gap, not a new device.

## 5. Requirements

#### MODIFIED: Select a pinned input and read channel peaks

**Before:** Live status covers output and MIDI only.

**After:** In a live session use `ff input list`, `ff input select <device-id>`, `ff input off`, `ff input status`, with text and `--json`. Device control is live-only, not undoable or batchable, never dirties the project. Every session starts Off. Status includes selected identity, state (off/active/lost/error), reason, stream configuration and one peak dBFS per 1-based channel. Report no level as null; distinguish active silence from unavailable by state. `ff status` exposes the input summary; keep existing output fields.

## 17. Acceptance

1. A scripted inventory counts calls: start, project load and status never open; list opens no stream. Select the second of two same-name devices. Build/play exactly one concrete handle; repeated select of the active ID is idempotent. Switching explicitly invalidates/stops old capture first. Off drops the stream; a stale callback cannot revive it.
2. Inject stereo blocks at 44100 and 48000 Hz, mixed supported formats, alternating lengths and silence. Peak is max absolute amplitude per channel in latest complete callback, in dBFS. No changes to master/output meters, recorded data or project history. Realtime peak/error publication neither allocates nor blocks.
3. Test absent ID, permission denied, failed play, unsupported config, changed default, loss/replug and late old errors. Retain requested ID and reason on failure, clear peaks; retry requires explicit selection. Verify no second microphone opens. `--no-audio` reports disabled and selection fails, not a fake success. No real device in tests.
4. Exercise parser/registry, JSON/text and structured errors including disk-only misuse. Add named test binaries below, review intentional command/status snapshots and document CLI examples.

### Verification Script

1. Implement and test the device lifecycle, peak conversion and error path with a fake backend. → verify: `cargo nextest run --locked -p ff-engine --test input_device`
2. Expose session commands and verify registry, CLI replies and help. → verify: `cargo nextest run --locked -p ff-cli --test input_device && cargo nextest run --locked -p ff-cli --test commands`
