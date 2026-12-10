# e14s04: Put Diva on a track from the CLI

## Requirements
MODIFIED: **Before:** agents assign catalog patches/kits with `track patch`; the plugin source is available only in a saved fixture. **After:** `fast-forward -p song.ffp track plugin t1 <descriptor-id>` assigns a discovered instrument to an existing note track. `track list --json` identifies the active source. `track patch t1 factory:init` switches back. Preserve clips, note velocities, automation, strip and sends. A fresh assignment has no old plugin bytes. Assigning the same ID is a no-op, not a patch reset. The same registry edit works in a session document and with `batch`, undo and redo. No new `track add` variant, picker or preset management.

Validate discovery at the engine command preparation boundary, including each command in a batch. Core applies the typed edit with no filesystem access. Unknown ID, non-instrument, invalid track and audio-track errors leave revision, saved file and runtime untouched. Do not require an installed plugin to inspect, remove or replace an unresolved track. Until live hot assignment ships, refuse unsupported audible swaps explicitly rather than playing some other patch.

Impact: `ff-core/src/registry.rs`, `model/document.rs`, `ff-engine/src/sound_library.rs` and `query.rs` feed both interactive and `-p` routing. `ff-cli/tests/commands.rs` runs registry examples; seed the feature-gated test instrument for the new example rather than requiring Diva. Update `crates/ff-cli/skill/references/{commands,sound-and-mix}.md`, help snapshots and descriptions in the same story. Gap: catalog ID tests do not cover a descriptor absent at open or rejection halfway through a batch. Budget about 225 authored lines.

Accepted limits: the CLI assigns the instrument; the final inspector opens its editor. No plugin catalog audition or host automation of knobs.

## 17. Acceptance
A subprocess using a temp project and a test-only CLAP entry lists, assigns, adds notes, exports a non-silent WAV and measures a non-null track level. It switches to a catalog patch, reopens and verifies the native assignment. In a device-free session exercise undo/redo and a failing multi-edit batch. Assert the before/after project bytes on refusal. Test-only feature forwarding in the CLI must not enable the fixture in normal releases or make `--no-default-features` require UI.