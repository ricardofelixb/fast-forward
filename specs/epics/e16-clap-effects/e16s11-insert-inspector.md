# e16s11: Choose a CLAP effect and open its editor in the track inserts panel

## Requirements
MODIFIED: **Before:** the inserts panel (`EffectsPanel::chain`, `crates/ff-ui/src/patch_panel/effects.rs:176–245`) lists inserts as "N. EQ" or "N. Compressor", offers "Add EQ" and "Add compressor" (218–230), and edits the selected insert. After e16s03 it would show a CLAP insert with nothing to edit. `PluginCatalog` (`crates/ff-ui/src/plugin_catalog.rs`) caches the instruments from `plugin list --kind instrument`. The instrument inspector (`draw_plugin`, `crates/ff-ui/src/patch_panel.rs:546–596`) shows the plugin name, a missing-plugin message and "Open editor". **After:**

- `PluginCatalog` keeps an instrument list and a new effect list, each loaded once per session from `plugin list --kind …`. The instrument picker still reads only the instrument list.
- Beside "Add EQ" and "Add compressor", a third control, "Add plugin…", opens a dropdown (the panel's existing `Dropdown`) of installed CLAP effects by name, with the vendor dimmed and sorted as `plugin list` sorts them. Choosing one sends `Command::InsertAdd { track, kind: Clap, plugin: Some(id) }`, and the new insert is selected. With no effects installed, the dropdown shows "No CLAP effects found" and adds nothing. Keyboard focus, Escape and the panel's focus ring work as for the other add buttons.
- A CLAP insert row reads "N. <plugin name>", or the descriptor ID when the plugin isn't installed, with " · bypassed" as today. Selecting it shows the plugin name, the descriptor ID and "Open editor" in the space where the EQ and compressor controls appear. The bypass, move and remove actions (`actions`) work unchanged. "Open editor" sends `Edit::OpenPlugin` with the insert ID as its target. `Edit::OpenPlugin` now carries a plugin target rather than a track, so the app runs `plugin show <target>`, and editor errors appear in the status line as they do for instruments. A missing plugin shows "Install this CLAP plugin and restart Fast Forward to restore its sound." and "Run plugin list --kind effect to find installed effects. Remove this insert or bypass it." instead of the button.
- New shot scene `tools/shot/track-effects-plugin.scene` shows a track with an EQ and an `ff.effect` insert selected. `tools/shot.sh` installs the CLAP fixture for this scene as it does for `picker-plugins`.

Reason for Depth: the panel's own `Dropdown` and the shared `draw_plugin` text keep effects and instruments looking and behaving alike, without a second picker.

Dependencies: [OK] e16s10's `plugin show <target>`, e16s01's `--kind`.

Impact: `crates/ff-ui/src/patch_panel/effects.rs` (`chain`, the insert row label, a CLAP view), `crates/ff-ui/src/plugin_catalog.rs`, `crates/ff-ui/src/patch_panel.rs` (`Edit::OpenPlugin`, missing-plugin text shared with `draw_plugin`), `crates/ff-ui/src/app.rs` (the `OpenPlugin` handler), `tools/shot.sh` (fixture switch at 35 and 325–336), new scene. Tests that depend on it: `crates/ff-ui/tests/track_effects.rs` (13, 60, 81, 129), `crates/ff-ui/tests/plugin_panel.rs` (24, 83), `crates/ff-ui/tests/patch_picker.rs`. Test gap: no UI test adds a hosted effect or opens an effect editor. About 380 authored lines.

Accepted limits: The effect list is read once per session, as instruments are. An effect installed while Fast Forward runs appears after a restart.

## 17. Acceptance
- `crates/ff-ui/tests/track_effects.rs`, with the fixture installed:
  - "Add plugin…" lists "Fixture Effect" and not "Fixture Synth", and choosing it adds `i2` with `kind` `clap`. Undo removes it.
  - The row reads "2. Fixture Effect", and bypass and move work through the panel.
  - "Open editor" issues `plugin show i2`.
  - A song whose insert names an uninstalled plugin shows the missing-plugin guidance and no button.
  - Keyboard: Alt+E, Tab to "Add plugin…", Enter, arrow and Enter adds the effect.
- `crates/ff-ui/tests/plugin_panel.rs` passes with `OpenPlugin` carrying a target.
- `bash tools/shot.sh track-effects-plugin` and `bash tools/shot.sh track-effects` produce both theme pictures, and both are looked at.
