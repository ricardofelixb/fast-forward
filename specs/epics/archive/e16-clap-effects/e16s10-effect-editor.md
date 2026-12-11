# e16s10: Open a CLAP effect's editor and report its latency from the CLI

## Requirements
MODIFIED: **Before:** `plugin show <track>` (`crates/ff-core/src/registry.rs:592`, `crates/ff-engine/src/session.rs:726–760`) opens or raises the embedded X11 editor of a track's live CLAP instrument. Nothing reports a hosted plugin's latency. **After:**

- A plugin target is a track ID (its CLAP instrument) or a CLAP effect ID (a track insert or a return effect). A new registry param type `PluginTarget` validates the form. `plugin show <target>` takes one, with the JSON argument `target` and the alias `track` so existing callers keep working. For an effect it waits for the live preparation, as it does for instruments, then opens the effect's editor through its `StateHandle` from the e16s06 registry. The errors stay `clap_editor_no_live_instance`, `clap_editor_unsupported` and `clap_editor_display`, plus `unknown_plugin_target` for an ID that names neither a track nor a CLAP effect and `not_clap_effect` for a built-in insert or return effect. A recorded activation error is returned as it is for instruments.
- New query `plugin info <target>` replies `{"target", "plugin", "name", "vendor", "kinds", "latency_frames", "buffer_frames", "latency_ms"}`:
  - `latency_frames` is the plugin's reported latency: from the live instance in a session with audio, or from an offline activation at the session or project rate otherwise.
  - `buffer_frames` is 64 for effects (the e16s04 slot) and 0 for instruments.
  - `latency_ms` is the total at the project rate, rounded to 0.1 ms.

  Text output prints one line, for example `i1  Fixture Effect  latency 96 frames (2.0 ms)`. A missing plugin fails with `clap_unavailable`.
- The fixture's `fixture-gui.clap` gains `ff.effect.gui`, an effect with the e16s02 echo and the fixture's X11 editor, so CI covers effect editors.
- `track insert list`, `mixer --json` and `status` don't change.

Reason for Depth: one `PluginTarget` type makes every plugin command (`show`, `info`, and e16s13's `param` and `preset`) accept instruments and effects with one lookup.

Dependencies: [OK] the e14 editor host and the e16s06 and e16s09 registries.

Impact: `crates/ff-core/src/registry.rs` (`PluginShow`, new `PluginInfo`, the `PluginTarget` param type and its completion), `crates/ff-engine/src/session.rs` (`show_plugin`, new `plugin_info`), `crates/ff-engine/src/live.rs` (latency read through the owner thread), `crates/ff-clap/src/owner.rs` (latency message), `crates/ff-clap/src/discovery/fixture.rs` (`ff.effect.gui`), `crates/ff-cli/src/output.rs`. Tests that depend on it: `crates/ff-clap/tests/editor.rs`, `crates/ff-engine/tests/plugin_show.rs:40`, `crates/ff-cli/tests/commands.rs` and the snapshots. Test gap: no test opens an effect editor or reads a plugin's latency. About 350 authored lines.

Accepted limits: `plugin info` reports latency but nothing compensates it (see e16s04). An offline `plugin info` activates the plugin briefly to read its latency, which may take as long as the plugin's start.

## 17. Acceptance
- `crates/ff-clap/tests/editor.rs`: `ff.effect.gui` opens and closes its embedded editor on the fixture's X11 path, like `ff.fixture.gui`.
- `crates/ff-engine/tests/plugin_show.rs`:
  - In a simulated-output session, `plugin show i1` for an `ff.effect.gui` insert, and for the same effect on `r1`, reaches the editor call.
  - A built-in EQ insert returns `not_clap_effect`, `x9` returns `unknown_plugin_target`, and `plugin show t1` for an instrument is unchanged.
- New `crates/ff-cli/tests/plugin_info.rs`: `-p` `plugin info i1 --json` for `ff.effect.latency` reports `latency_frames` 32, `buffer_frames` 64 and `latency_ms` 2.0 at 48 kHz. An instrument target reports `buffer_frames` 0, and a missing plugin returns `clap_unavailable`.
- The commands snapshot is reviewed. commands.md documents `plugin info` and the target form of `plugin show`, sound-and-mix.md explains the reported latency, and the skill tests pass.
