# e11s03: Choose and check the route in Ctrl+,

## 1. Story

Settings offers Off, explicit input IDs with distinguishable labels, refresh, and a track-ID selector with optional channel assignment. Show input state, reason, actual Hz, channel count and selected track peak separately from output. Display missing assignments even when disallowed by the current device. Keep the picker open on errors and let users retry explicitly.

5 BCPs. P0. One PR. Dependencies: e11s02.

Accepted limits: No mixer redesign or new settings storage. Shots show a disabled session, not hardware evidence.

## 3. Context and dependents

`crates/ff-ui/src/settings.rs::show` takes a read-only Status; app.rs, key handling, the subscription/repaint loop and egui tests depend on modal focus and scroll behavior. Keep existing output diagnostics. Submit the same session commands as the CLI and render their authoritative replies; do not cache a second device choice. SessionHandle meters and mixer view report output; do not relabel them as input. Missing coverage: selecting among duplicate labels, pending loss while stopped, track deletion under a picker and modal input leaking into transport. [OK] existing egui, egui_kittest and shot runner.

## 5. Requirements

#### MODIFIED: Choose and check the route in Ctrl+,

**Before:** Ctrl+, is read-only and shows only output diagnostics.

**After:** Settings offers Off, explicit input IDs with distinguishable labels, refresh, and a track-ID selector with optional channel assignment. Show input state, reason, actual Hz, channel count and selected track peak separately from output. Display missing assignments even when disallowed by the current device. Keep the picker open on errors and let users retry explicitly.

## 17. Acceptance

1. Test mouse and keyboard selection, refresh with reordered inventory, Off, removal and cancel/close. Focus/navigation never selects a mic by itself. Refresh never starts a stream. No stale row-index assignment when tracks/devices disappear. Compare commands/state with CLI including undo of channel edits but not device selection.
2. Inject an independent peak into a stopped fake session: repaint while visible, reflect silence, then clear on loss without user input. Mark disabled/unavailable in text, not just color. Keep output fields, Esc dismissal, scrolling, narrow viewport and key isolation.
3. Extend `tools/shot/settings.scene` with track/channel assigned under `--no-audio`. Run shot and look at both PNG images for readable selected channel, disabled reason and focus. Use injected egui fixture for active and lost readings, not a hidden production fake-mic CLI. Include hardware-check.md steps in user documentation; label as unrun unless operator supplies independent evidence.

### Verification Script

1. Wire selections, live refresh and keyboard isolation; exercise fake state transitions. → verify: `cargo nextest run --locked -p ff-ui --test input_settings && cargo nextest run --locked -p ff-ui --test settings`
2. Extend the deterministic scene and inspect both palettes. → verify: `bash tools/shot.sh settings && test -s target/shots/settings-dark.png && test -s target/shots/settings-light.png`
