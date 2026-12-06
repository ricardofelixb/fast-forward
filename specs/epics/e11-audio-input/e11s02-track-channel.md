# e11s02: Keep each track’s input channel with the project

## 1. Story

`ff track input <track-id> <channel|off>` edits either kind of track, live or on disk. Store only optional 1-based channel (1..65535), absent by default and omitted when unset. Expose in track list/state. `ff input status` lists assignments by stable track ID, resolved state and peak; no assignment is Off, never channel 1 by default. Multiple tracks may share a channel.

5 BCPs. P0. One PR. Dependencies: e11s01.

Accepted limits: No per-track device, recording mode or change to track kind/arming rules.

## 3. Context and dependents

`crates/ff-core/src/model.rs` serializes Track; core model edits, file validation, undo, batch and registry are shared by ff-cli disk routes and engine live requests. Session status resolves the current project against s01 input. Dependents include Track/state JSON, Settings, MIDI arm and rendering; do not overload arm or change playback/measure. Missing coverage: legacy files, different machines/channel counts and undo while input is active. [OK] existing serde and command infrastructure only.

## 5. Requirements

#### MODIFIED: Keep each track’s input channel with the project

**Before:** Tracks have no logical input assignment.

**After:** `ff track input <track-id> <channel|off>` edits either kind of track, live or on disk. Store only optional 1-based channel (1..65535), absent by default and omitted when unset. Expose in track list/state. `ff input status` lists assignments by stable track ID, resolved state and peak; no assignment is Off, never channel 1 by default. Multiple tracks may share a channel.

## 17. Acceptance

1. Old files load unchanged. Save/reopen two assigned tracks; assert only numbers persist, never device identity or live signal. Reject zero, negative, overflow and unknown track without mutation; validate malformed stored channel too. Cover batch rollback, dirty, undo/redo and disk CLI.
2. Same portable file, different fake interfaces: channel out of range stays assigned and explicitly unavailable, never clamped. Editing assignment without a device is valid and never starts a stream. Resolve on load/open, undo/redo, track removal, active device switch/loss and Off. Muting, solo, pan, volume and transport do not affect input peak. Test two distinct channels with different injected peaks and identical-channel sharing.
3. CLI IPC and disk edits agree. Compare saved project after device changes; meter polling is read-only.

### Verification Script

1. Implement portable edit, validation, legacy/save/undo and command tests. → verify: `cargo nextest run --locked -p ff-core --test input_channel && cargo nextest run --locked -p ff-cli --test input_channel`
2. Join current assignments to device readings and exercise live changes. → verify: `cargo nextest run --locked -p ff-engine --test input_channel`
