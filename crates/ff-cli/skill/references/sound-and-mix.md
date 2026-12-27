# Sound and mix

Start with the smallest edit that could match what the user hears. Use the track ID, and measure the same beat range before and after. These commands use the live session unless you add `-p song.ffp` for a project on disk.

Use the [mixing guide](mixing.md) to balance the whole song and set final loudness.

## Find a sound

- Start with `fast-forward patch list --category bass`. Use `fast-forward patch list --kind patch` to skip kits, or `fast-forward patch list --search lowpass` to search names, categories and tags.
- Use `fast-forward patch show factory:bass` to see its blocks, settings and cables.
- Run `fast-forward kit list`, then `fast-forward kit show factory:drums` to see the notes that trigger its pads: 36 Kick, 37 Rim, 38 Snare, 39 Clap, 42 Closed Hat, 45 Low Tom, 46 Open Hat, 50 High Tom.
- In a live session with audio, `fast-forward patch audition factory:pluck` lets you hear the sound without assigning it. To swap the sound on `t3`, use `fast-forward track patch t3 factory:bass`.

### Installed CLAP instruments

In the window, select a note track and press `B` to open the Instrument picker. Choose **Plugins** to see installed CLAP instruments by name and vendor. Search by name, then click an instrument or select it and press `Enter`. For the assigned CLAP instrument, choose **Presets** to browse its presets if available. Search by name, category, collection or feature. Click a preset or press `Enter` to load it and keep the picker open. Plugins and presets cannot be previewed in the picker.

Run `fast-forward plugin list --json` to see installed instruments and effects by descriptor `id`, with `name`, `vendor` and `kinds`. Add `--kind instrument` to find instruments for note tracks, or `--kind effect` to list only effects. Effect listing reports declared features, not whether Fast Forward can use the plugin. Use the ID, not the `.clap` filename. The running session scans its own roots on first lookup; restart it to pick up changes. Without a session, the CLI scans directly. Fast Forward searches the colon-separated roots in `CLAP_PATH` in order, then `~/.clap`, then `/usr/lib/clap`. Use only trusted roots: discovery loads native code. The command does not install or download plugins.

On a note track, run `fast-forward track plugin t3 ID` or `fast-forward -p song.ffp track plugin t3 ID` on disk. Replace `ID` with one from your list. This changes only the note track's sound; assigning the same ID again keeps its saved plugin state. You can assign a CLAP instrument during playback; if it fails to load, the previous assignment stays in place. `undo` and `redo` can restore a track with a missing instrument, but won't replace a working assignment with a missing one during playback. Check the source with `fast-forward track list --json`. With audio enabled, arm the track with `fast-forward track arm t3` to play it from a MIDI keyboard while stopped or playing. Record as usual to make editable notes. Use `render` or `measure --track t3` to hear or inspect the instrument without live audio. To switch back, run `fast-forward track patch t3 factory:init`, even if the old plugin is missing.

Select the track and press `I` to show the inspector. Click **Open editor**, or press `Tab` until the button has focus and then press `Enter`. This opens or raises the same live editor as `fast-forward plugin show t3`. If the plugin is missing, the inspector shows its saved ID and how to install or replace it. Closing the editor leaves the synth running. This command needs a running session with audio; it does not work with `-p` or `--no-audio`. If the plugin is missing, install it before opening the project again. If it does not support embedded X11, Fast Forward cannot show its editor. If the X display is unavailable, start the session with a working `DISPLAY` (XWayland on Wayland). XWayland is needed only for the editor, not for playback or export. With `--json`, success returns `command` and `track` for an instrument, or `command` and `target` for an effect.

Run `fast-forward plugin preset list t3 --find "soft bass" --json` to browse an instrument's presets. To browse an insert or return effect, pass its effect ID instead, as in `fast-forward plugin preset list i1 --json`. Each search term must occur in the name, category, collection or features, ignoring case. Use `ref` to identify a preset within this plugin: a file path, `path#load_key` for a preset inside a file, or `plugin#load_key` for a built-in preset. The first listing indexes the plugin's preset files. In a live session, add `--no-wait` and poll until `complete` is true. If the list reports `supported: false`, the plugin has no preset discovery and no registered folder. To use preset files with a plugin that can load them, run `fast-forward plugin preset folder set ff.fixture.folder ./presets` with your plugin ID and folder. The setting applies to all songs. Use `plugin preset folder list --json` to check registrations, `plugin preset folder remove <plugin-id>` to clear one, or run `set` again to rescan after adding files. A plugin with preset discovery ignores its registered folder. Folder presets list and load like discovery presets; the list reports `folder` and marks rows with `source: "folder"`. The instrument picker labels those rows **Folder**.

Copy a `ref` from that list and run `fast-forward plugin preset load i1 'plugin#long' --json`, substituting your target and ref. A case-insensitive name also works if it matches just one preset. Both replies include `target`, `plugin`, and either `track` for instruments and inserts or `return` for return effects. The load reply adds the loaded `preset` (`name`, `ref`, `category`, `collection`). In a live session, use `fast-forward undo` to restore the sound you had before loading, including editor tweaks. Loading state may interrupt held notes. Use `-p song.ffp` to load directly on disk. The song keeps the sound in its plugin state, not the preset name or a link to the file. A plugin must support preset loading; a registered folder can replace discovery, but it cannot make an unsupported file load.

To find a knob by name, run `fast-forward plugin param list t3 --find "filter cutoff" --json`. Each word must occur in the parameter name or module, ignoring case. Add `--automatable` to show only writable, automatable parameters. The list omits hidden parameters and shows values in the plugin's own units. Run `fast-forward plugin param get t3 "Filter/Cutoff" --json` to read one knob by its exact name or `module/name`, ignoring case. If a name is ambiguous, use the module or the numeric ID. IDs are stable within a plugin and also work for hidden parameters. Both commands include unsaved editor tweaks when the plugin is live; with `-p` or without live audio they read the stored state instead.

Set a value in the plugin's own units with `fast-forward plugin param set t3 "Filter/Cutoff" 440`. Add `--text` to let the plugin interpret a value such as `"440 Hz"`. With `--json`, compare the new `param` with `previous.value` and `previous.text`. Sets are undoable, work in `batch`, and are saved in the plugin state. A live set normally takes effect at the start of the next 64-frame block, even when stopped. Fast Forward captures state before and after the edit. If the audio processor can't apply the change in time, Fast Forward edits the captured state and loads it into the live instance. Loading state, including on undo or redo, may interrupt held notes. If the plugin rejects the load, Fast Forward reports `clap_state_load` and leaves the edit uncommitted.

#### Worked example: Sweep an installed instrument

Start with a note track `t3` and similar notes in the first and last bars of an eight-bar phrase. Replace the example plugin ID, knob name, preset and numbers with results from your lists. This example assumes the cutoff is writable and automatable, takes plain values from 200 to 8000, and the plugin offers a preset named `Soft Bass`. Add `-p song.ffp` to the project commands for disk edits.

```sh
fast-forward plugin list --kind instrument --json
fast-forward track plugin t3 ID
fast-forward plugin param list t3 --find cutoff --automatable --json
fast-forward plugin param set t3 "Filter/Cutoff" 440 --json
fast-forward plugin param get t3 "Filter/Cutoff" --json
fast-forward plugin preset list t3 --find bass --json
fast-forward plugin preset load t3 "Soft Bass" --json
fast-forward plugin param get t3 "Filter/Cutoff" --json
fast-forward automation set t3 "param:Filter/Cutoff" 0 200
fast-forward automation set t3 "param:Filter/Cutoff" 32 8000
fast-forward render sweep.wav
fast-forward measure --track t3 --from 0 --to 4 --tail 0 --json
fast-forward measure --track t3 --from 28 --to 32 --tail 0 --json
```

Read the knob again after loading: the preset replaces the edit. `automation set` takes plain numbers only, not `--text`, and resolves `param:<name>` or `param:<module/name>` to a saved `param:<id>` lane. Use `param:<id>` directly if needed. An enabled lane wins during playback, render and measurement; a live set can change the knob immediately, but the lane takes over at its next changed value. For an opening filter, listen to the WAV and look for a higher `centroid_hz` in the last bar.

`save` captures the current patch of each live CLAP instance that supports state. The bytes live in the project file, not a separate preset. Opening the project restores the patch if the installed plugin accepts it. Live `render` and `measure` use a copy of the current sound without saving it or clearing `dirty`. If an instrument is missing, saving preserves its last stored state; install the instrument before rendering a mix that needs it.

### Qualify Diva on a desktop

Run this musician check outside CI and implementation jobs, on a native Wayland desktop with XWayland and Diva installed. Leave the installer link at `~/.clap/u-he/Diva.clap`; don't copy its library elsewhere. The free test synth can't qualify Diva.

1. In a new scratch folder with an unused session, run `fast-forward plugin list --json` and record Diva's ID. Get the version from Diva's editor or installer; the list doesn't show it. Run `fast-forward project new diva-control.ffp` and `fast-forward -p diva-control.ffp track list --json`. Add a note track if there isn't one, and use its ID for `t1`. Assign Diva with `fast-forward -p diva-control.ffp track plugin t1 ID`. With the same `-p` prefix, add a sustained chord: `note add t1 C3 0 32 --vel 90`, `note add t1 G3 0 32 --vel 90` and `note add t1 C4 0 32 --vel 90`.
2. Run `fast-forward -p diva-control.ffp plugin param list t1 --json`, then repeat with `--find cutoff`. Record the main filter cutoff's ID, `module/name`, range, value and text. Count the parameters from the unfiltered list with `--automatable`. Use the actual name and range below; don't assume another build uses the same ones.
3. Measure a baseline with `fast-forward -p diva-control.ffp measure --track t1 --json`. With the same `-p` prefix, use `plugin param set t1 "NAME" 200`, replacing `200` with a low value in the cutoff's range. Then run `plugin param get t1 "NAME" --json`. Check that the value and text changed and that the same measurement now has a lower `centroid_hz`.
4. Run `fast-forward -p diva-control.ffp plugin preset list t1 --find bass --json`. Look for categories such as `1 BASS`. With the same `-p` prefix, run `plugin preset load t1 "PRESET"` using the name, or its `ref` if the name is ambiguous. Read the cutoff with `plugin param get` to check the preset value. Open the saved song with `fast-forward open diva-control.ffp`, then open the editor from the inspector and confirm the sound. Disk edits don't carry undo history into a session: set the cutoff back to the low value and load the same preset again in the session. Undo should restore the pre-load sound; redo should bring the preset back. In the Instrument picker's **Presets** category, load another preset and undo it.
5. In the session, run `fast-forward automation set t1 "param:NAME" 0 200` and `fast-forward automation set t1 "param:NAME" 32 8000`, substituting the cutoff name and valid low and high values. In the timeline, press `Shift+V`, search `cutoff` and confirm the lane is there. Play the song and listen for the filter opening over eight bars, both with the editor closed and with it open.
6. Run `fast-forward render sweep.wav` and `fast-forward measure --track t1 --from 0 --to 4 --json`, then measure beats 28–32 with `--from 28 --to 32`. The last bar's `centroid_hz` should be clearly higher and the WAV should audibly sweep. Save and quit, then run `fast-forward -p diva-control.ffp render reopened.wav` and repeat both measurements with `-p diva-control.ffp`. Compare the sound and readings with the session's; Diva's WAV hashes may differ.
7. Record Diva's version, cutoff ID and name, preset name, both pairs of measurements and listening observations. Don't record proprietary state bytes. Leave Diva acceptance pending and name any failed or unrun step.

Keep the editor checks separate from the sweep so the lane doesn't mask manual edits. With the lane off, try the armed instrument and check mouse drags, menus and redraw while stopped and playing. Change a knob; close and reopen the editor and check that the tweak remains and `status --json` reports `dirty`. Before saving, confirm the edit on a non-silent render. Save, quit and reopen in a fresh session to check the patch and knob again. On Hyprland, check that the fixed-size editor floats at the plugin's size without blank space. In a separate scratch song, open Diva editors on two tracks. If checking for a shared X11 connection, distinguish Diva's sockets from Fast Forward's two parent-window connections. Check input and redraw in both editors, and confirm that closing either leaves the other responsive. Record the compositor and XWayland versions and the sizing and two-window results.

## Installed CLAP effects
Start with a live song with notes or audio on `t1`. Run `fast-forward plugin list --kind effect --json` and replace `ID` with the echo's descriptor ID, not its filename. Use the insert, return and effect IDs returned by the add commands.
```sh
fast-forward track insert add t1 clap --plugin ID
fast-forward return add Echo
fast-forward return effect add r1 clap --plugin ID
fast-forward send set t1 r1 -6
```
Look up knobs with `fast-forward plugin param list i1 --find feedback --json` and ranges with `fast-forward automation targets t1 --json`. Find a preset with `fast-forward plugin preset list i2 --json`. This example assumes `Feedback` takes `0.8`, `Mix` is automatable from `0` to `1`, and the echo has a `Long` preset.
```sh
fast-forward plugin info i1 --json
fast-forward plugin info i2 --json
fast-forward plugin param set i1 Feedback 0.8 --json
fast-forward plugin preset load i2 Long
fast-forward automation set t1 i1.param:Mix 0 0
fast-forward automation set t1 i1.param:Mix 4 1
fast-forward render echo.wav
```

Listen past the last note in the WAV and look for a non-null `rms_dbfs` in `fast-forward measure --return r1 --json`. To hear what the insert adds, compare `fast-forward measure --track t1 --json` and the render with the insert bypassed. Omit `--tail` for automatic tails. Add `-p song.ffp` to edit or render on disk. If `plugin preset list` reports `supported: false`, register the installed preset folder with `fast-forward plugin preset folder set ID /path/to/presets`, then list again. The plugin must still accept file-location loads.

Find insert IDs and `state_bytes` with `fast-forward track insert list t1 --json`, and return effect IDs with `mixer --json`. Use effect IDs to move, bypass or remove effects and as plugin targets. In a live session with audio, `fast-forward plugin show i1` opens an effect editor. You can automate track volume, sends like `send.r1`, patch filter cutoffs, EQ band frequency and gain like `i1.band1.frequency` and `i1.band1.gain`, and automatable CLAP instrument and track insert parameters. You cannot automate return effects, return volume, pan, master or compressor settings.

`plugin info` reads name, vendor, kinds and latency from a live instance or briefly starts the plugin with saved state. Use a track ID for a CLAP instrument and an effect ID for an effect. `latency_frames` is the plugin's delay. `buffer_frames` is 64 for effects and 0 for instruments. `latency_ms` is their sum at the project rate, rounded to 0.1 ms. Fast Forward reports the delay without compensating for it.

With live audio, effects keep ringing after `stop`, seeks and loop wraps. Bypass passes audio through while the tail continues unheard. A missing or incompatible effect passes audio through live and appears by effect ID in `status --json` under `plugin_errors`. Offline `render` and `measure` restore saved CLAP inserts and report `clap_unavailable` with the track, insert and plugin IDs if a load fails. Each active insert delays the track and its sends by 64 samples plus plugin latency. Automatic tails wait for effects to stop ringing, up to 30 seconds. Use `--tail` for a fixed duration.

### Return chains

To combine effects, start with `fast-forward return add Space --effect reverb`, then append the CLAP effect as above. Try `fast-forward return effect bypass r1 reverb1 on` or `fast-forward return effect move r1 i1 1` with the IDs in `mixer --json`. CLAP effects share the track insert ID sequence and don't accept `--id`. Move positions count from 1. `return effect set` only edits built-in effects; use `plugin param set` for CLAP effects. Moving or bypassing a live return effect keeps its instance and tail. `save` captures its state; undoing removal restores the state captured before removal. `render` and `measure --return r1` process effects in chain order. A missing or incompatible effect on a fed return fails with `clap_unavailable` and names the return, effect and plugin IDs. Active CLAP effects delay the wet signal by 64 samples plus their own latency; the dry tracks are not delayed to match. The 30-second automatic tail limit includes return effects. The master chain takes the same effects through `master effect add`, `bypass`, `move`, `set` and `remove` without a return ID, as in `fast-forward master effect add compressor`. It processes the whole mix before the limiter. `mixer --json` lists the chain under `master.effects`. Set built-in values with `fast-forward master effect set eq1.low_gain -3` and CLAP values with `plugin param set`. Keep the master fader at 0 dB or below. With `--gain-db` alone the limiter stays on or off as it was; while off, its input gain is ignored.

### Qualify Outer Space 2 on a desktop

Run this musician check outside CI and implementation jobs, on a native Wayland desktop with XWayland and AudioThing Outer Space 2 installed. The fixture does not qualify Outer Space 2.

1. In a new scratch folder with an unused session, run `fast-forward plugin list --kind effect --json`. Record Outer Space 2's ID and `kinds`; get its version from the editor or installer because the list doesn't show it. Check that `fast-forward plugin list --json` still lists instruments, and that the Instrument picker's **Plugins** category doesn't offer Outer Space 2. The unfiltered CLI list can include effects.
2. If needed, run `fast-forward project new space.ffp`, then run `fast-forward serve space.ffp`. Add a note track with a short, dry patch and staccato notes with gaps over two bars. Add a return. Press X to open the mixer below the arrangement without closing the piano roll. Select the return's strip and add Outer Space 2 from **Plugins** in the **Return effects** panel. Send the track to the return at -6 dB. Use `fast-forward plugin info i2 --json` (substitute your effect ID) to record `latency_frames` and `latency_ms`.
3. Play and listen for echoes between notes, after the last note, and after stopping as the tail fades. Open the editor both from **Open editor** in the return panel and with `fast-forward plugin show i2`. Check that Fast Forward hosts the embedded editor, that turning the feedback or time knob changes the live echoes, and that `fast-forward status --json` shows `dirty`.
4. On a second track, add Outer Space 2 as an insert from the inspector's **Add plugin…** list and open its editor there. Add a built-in EQ above it. Bypass the plugin, move it above the EQ, and remove it, undoing each operation to check that the prior sound returns.
5. Check that `fast-forward plugin preset list i2 --json` initially reports `supported: false` (use an unregistered plugin in this check). Run `fast-forward plugin preset folder set ID ~/.local/share/AudioThing/Presets/OuterSpace2` with the descriptor ID from step 1. List again and check for `.atp` presets with `source: "folder"` and categories `Factory`, `Supremeja`, `Ping Pong` and `Ry Manning`. Check that `--find ping` narrows the list. Load one by name with `fast-forward plugin preset load i2 "NAME"`. Check that the editor shows the preset, that the echoes change, and that undo restores the prior sound. If the plugin refuses the file with `preset_load_failed`, record its message and continue; registering a folder cannot make file-location loads work. Use `fast-forward plugin param list i2 --find feedback --json` and `plugin param set` to set a knob by its reported name. On the insert track, use `Shift+V` in the timeline to automate an insert parameter and listen for it during playback.
6. Run `fast-forward render space.wav` and listen for the echo decay after the final note. Check that `fast-forward measure --return r1 --json` (substitute your return ID) reports signal. Save, quit and start `fast-forward serve space.ffp` again. Listen for the same echoes and check both editors for the saved settings. Compare `fast-forward -p space.ffp render reopened.wav` by ear; the files need not be bit-identical.
7. Record the plugin version, reported latency, preset name and folder load result, return measurement and listening observations. If a step fails or hasn't run, name it and leave Outer Space 2 acceptance pending.

## Edit a sound

Factory patches are read-only: "is a factory patch. Copy it first". A project patch is shared by every track that uses it. Check `fast-forward patch list` for those tracks before editing; copy the patch if only one track should change.

1. Copy: `fast-forward patch new darkbass --from factory:bass`.
2. Assign only to the track you want to change: `fast-forward track patch t3 darkbass`.
3. Edit: `fast-forward block set darkbass filter1.cutoff 120`. Use `fast-forward blocks` to look up block kinds and their parameters, and `fast-forward patch show darkbass` to check the setting.
   `blocks --json` lists the catalog with scope, ports, units, ranges and defaults. On `osc`, `unison` is an integer from 1 to 7 and defaults to 1. `spread` is the total detune from lowest to highest copy, from 0 to 100 cents, and defaults to 20. One voice or zero spread gives the original single oscillator. Unison stays mono. `chorus` is a track block with `rate` in Hz, `depth` in ms and `mix` from 0 to 1. Use it in a patch or on a return. `delay` has `spread` from 0 to 1. At 0 both sides use `time`; at 1 the right side uses half `time` and the left is unchanged.

On a kit track, open the inspector with `I` and select a pad. Its sound blocks appear below the pad list. From the pad list, press `Tab` to focus the parameters, `Up/Down` to select one and `Left/Right` to adjust it. `Enter` still replaces the pad's sound. Copy a factory kit before editing it; changing a factory pad sound in a project kit asks to copy the patch and reassign that pad. Editing a project patch changes it everywhere the song uses it.

From the CLI, copy a pad's patch, edit the copy and assign it to the pad if you want to change only that hit.

## Reuse sounds in other songs

- Save a patch with `fast-forward patch export darkbass`. With no filename, this writes `darkbass.json` in `Fast Forward/Sounds` under the XDG Music folder or `~/Music`. It creates the folder on first save. With either `patch export` or `kit export`, omit the filename and add `--as NAME` to save a library copy under a different name without renaming the original. Existing library sounds are left alone unless you pass `--replace`. If a filename is taken but does not contain the requested library sound, use `--as NAME` instead. The library does not bundle audio files, so patches must use factory samples or no samples.
- Find saved patches with `fast-forward patch list --origin library`. Inspect one with `fast-forward patch show library:darkbass`. Assign it with `fast-forward track patch t3 library:darkbass`, `fast-forward track add Bass --patch library:darkbass`, or `fast-forward kit pad set beats 36 library:darkbass`. The song keeps an editable copy and reuses an identical project patch. If the name is taken by a different project sound, rename that sound first.
- Save a kit to the same folder with `fast-forward kit export beats`. Replacing a kit updates its bundled pad patches, not standalone library patches or factory sounds. Find it with `fast-forward kit list` and inspect its pads with `fast-forward kit show library:beats`. Assign it with `fast-forward track patch t3 library:beats`. This copies the kit and its bundled project patches in one edit. If a kit or bundled patch conflicts with a different project sound, rename that sound and try again. Nothing is copied on conflict.
- In a live session with audio, preview with `fast-forward patch audition library:darkbass` or `fast-forward kit audition library:beats`. Add `--pad C2` to hear only that kit pad. `fast-forward patch audition library:beats --pitch C2` previews the same pad. None of these commands imports sounds or edits the song.
- To balance drum hits, run `fast-forward measure --track t1 --pad 39 --json` and compare `peak_dbfs` with other pads over the same beat range. `--pad` also accepts a note name or label such as `Clap`. The measurement is post-fader and excludes other pads and the master. Choose a range that overlaps a note for the pad or the command returns an error.
- To share a kit file, run `fast-forward kit export beats beats.json` and `fast-forward kit import beats.json --as new-beats` in the other song. `--as` changes only the kit name. Kit files bundle project patches and keep factory references. Kits that use non-factory sample files cannot be exported.

## From words to edits

Use the IDs returned by edits and list commands in place of the example insert `i1` and return `r1`.

| What the user says | Smallest edit to try | How to check |
|---|---|---|
| Darker or brighter | Try lowering or raising the cutoff on a copied patch: `fast-forward block set darkbass filter1.cutoff 120`. To leave the patch alone, use `fast-forward track insert add t3 eq`, then `fast-forward track insert eq t3 i1 3 --shape high_shelf --frequency-hz 2000 --gain-db -3` for darker, or boost the shelf for brighter. | Compare `centroid_hz` in `fast-forward measure --track t3 --json`: look for a fall or rise, respectively. Check the notes and beat range you want to change. |
| Louder or quieter | Read the current setting first. For a track, set an absolute level with `fast-forward track volume t3 -3`. For a louder delivery copy, keep the master fader at 0 dB or below and adjust the limiter's input gain with `fast-forward master limiter on --gain-db 6`. Read `master.limiter_gain_db` in `fast-forward mixer --json`; lower it for a quieter mix. If drive is already at 0 dB, lower the master fader. | Use `fast-forward measure --track t3 --json` for track RMS. Without volume automation, a 3 dB fader change moves the audible track's RMS by 3 dB. For the whole mix, compare `lufs`, `peak_dbfs` and `limiter_reduction_db` in `fast-forward measure --json`. |
| Muddy, boomy, parts fighting | Run `fast-forward clash t1 t2 --from 0 --to 16 --json` over beats where both play. On the part that gives way, use a peak cut at the shared range or high-pass it if it doesn't need those lows. | Rerun `clash` over the same beats. After a high-pass, look for lower `overlap`, even if the drop is modest. After a peak cut, check that the cut part's `a_db` or `b_db` falls by about the cut depth and look for `louder` to shift toward the other part. Check the cut with `spectrum`. See the [carve example](mixing.md#worked-example-carve-a-full-mix-around-a-bass). |
| Thicker saw or lead | On an editable saw or square patch, try `fast-forward block set mylead osc1.unison 5`. Start with the default `osc1.spread` of 20 cents across all the copies. Keep unison at 1 on pure sine and organ-style sounds if the detuning makes them sound out of tune. | Listen to the next note after the edit. Compare `peak_dbfs` and `rms_dbfs` over the same range. Unison thickens the sound in mono, not in stereo. |
| Left, right, wider | Pan to move a sound. To widen the sound itself, add `chorus` to a copied patch and route its signal through the chorus into `out.in`. Set `rate` for speed, `depth` for delay variation and `mix` for the wet amount. Or use `fast-forward return effect add r1 chorus` and send the track to `r1`. | Compare `side_to_mid_db` before and after with `fast-forward measure --track t3 --json`. Listen in stereo and check the mono fold-down. |
| Punchier, tighter, pumping | Try `fast-forward track insert add t3 compressor` to tame peaks. For punch, let the initial hit through with a slower attack. For pumping, trigger gain reduction from another track with `fast-forward track insert compressor t3 i1 --threshold-db -22 --detector t1`. | Use `fast-forward track insert list t3` to confirm the settings and detector, then listen to the hits or the ducking against `t1`. |
| More space, echo | Use `fast-forward return add Space`, then `fast-forward return effect add r1 reverb` for space or add `delay` instead for echo. Feed it with `fast-forward send set t3 r1 -12`. For staggered echoes, try `fast-forward return effect set r1 delay1.spread 0.5`. The default `0` leaves both sides at the same delay time. | Use `fast-forward measure --return r1 --json` to check for signal when `t3` is audible, then listen to the tail. |
| Fade, sweep, build | Run `fast-forward automation targets t3 --json` first. Start with `volume` for a level ride, or look for `filter1.cutoff` on a patch with a filter. For a fade, set points with `fast-forward automation set t3 volume 0 0` and `fast-forward automation set t3 volume 32 -60`. For a sweep, set different cutoff values at those beats. See the [mix automation guide](mix-automation.md). | Check the points with `fast-forward automation list --json`. Measure early and late ranges for the expected change in level or centroid. |
| Out for a while | Use `fast-forward track mute t3 on`, then `fast-forward track mute t3 off` to bring it back. If it should drop out for specific bars on each play, set a low volume across that beat range with automation and restore the level after it. | Check `muted` in `fast-forward mixer --json`, or the points in `fast-forward automation list --json`, then listen across the change. Track measurements still hear muted tracks. |

For CLAP lanes, use `automation targets OWNER --all --json` for instance IDs, parameter IDs, ranges and reasons a visible parameter cannot be automated. Use a track, return or `master` as the owner. Follow the [installed instrument example](#worked-example-sweep-an-installed-instrument) for instruments or the [one-return throw](mix-automation.md#reverb-and-delay-throws-before-a-change) for a bus effect. The lane keeps its saved range until cleared. If the plugin cannot be opened, discovery still lists native controls and saved lanes for the assigned plugin. Replacing the plugin or removing its effect leaves the lane `unresolved`; use the saved target to list, disable, or clear it. Clear the old lane before using the same parameter ID on a replacement. For a Level ramp, compare `rms_dbfs` instead of `centroid_hz`.

CLAP lanes update every 64 frames live and in renders. Bypassing an effect pauses its automation; turning bypass off sends the current value. Track `Shift+V` searches the same automatable targets used by the CLI. Use the CLI to draw lanes on returns and master.

## Check a mix against a reference

List the files in `~/Music/References` before mixing. Checking a project folder alone misses this library. Give the user's chosen reference priority. Otherwise choose an authorized local track with similar groove, instrumentation and density. One good match is enough. If none fits or the library is unavailable, use the original mix as your baseline and proceed. Never fetch music or commit audio, private filenames or paths.

Compare the busiest similar passages, chorus to chorus or drop to drop, not whole-song averages. Project `measure` uses beats; file `audio measure` uses seconds. For an eight-bar drop in 4/4, measure 32 beats of the project with no tail. If the reference drop starts at 66 seconds and spans eight bars at 120 BPM, measure seconds 66–82. `audio measure` reads WAV, FLAC, MP3 and Ogg Vorbis at their native sample rates. Replace the example file and ranges with yours:

```sh
fast-forward -p song.ffp measure --from 64 --to 96 --tail 0 --json
fast-forward audio measure reference.mp3 --from 66 --to 82 --json
```

- **Match loudness:** Work on scratch copies of the passages outside the song. Turn down the louder copy by the measured `lufs` difference in dB. Remeasure, check for clipping and fine-tune by ear until they sound equally loud. Never change either master to match. [Live A/B](session.md#leave-mix-edits-ready-for-ab-review) with `ab match on` trims B's playback against A within the project. It doesn't match external files or change renders. At delivery, name the reference you compared and the passages you checked, or explain why you used the original alone. Only report comparisons you made.
- **Punch:** Compare `plr_db` (true peak minus LUFS). A smaller PLR can mean the hits have less room above the body of the mix. Check `true_peak_dbtp` independently of `peak_dbfs`.
- **Width and mono:** `side_to_mid_db` is left-minus-right RMS relative to left-plus-right RMS. Hard-panned mono reads 0 dB, so check pan before treating it as stereo width. `phase_correlation` ranges from -1 (opposite polarity) to +1 (same shape); use `low_phase_correlation` and `low_mono_loss_db` below 120 Hz for mono and club safety. If low correlation is negative or mono loss is far below 0 dB, listen for disappearing bass and check polarity, width and delays, even if full-band correlation looks fine.
- **Tone and small speakers:** Compare `centroid_hz` and `low_db`, `low_mid_db`, `mid_db` and `high_db`. These bands are relative to full-band RMS. Inspect bass harmonics at 150–300 Hz with `fast-forward spectrum --track t3 --from 64 --to 96 --json`, using the bass track ID and drop range. `small_speaker.survival_db` shows how much RMS remains in the 150 Hz–5 kHz mono simulation. Its four sub-bands are relative to the simulated speaker's RMS. Compare `upper_bass_db` (150–300 Hz) to `low_mid_db` and `mid_db` (300–2500 Hz together) so the bass isn't buried on small speakers. Use the readings to decide what to listen for, not as EQ targets.

## What the reading proves

A lower `centroid_hz` means the track got darker by that measure. It doesn't tell you whether it's the bass the user wanted. Report the before and after numbers and ask the user to listen: “The bass centroid fell from X Hz to Y Hz. Is that dark enough, or should the bass keep more bite?”

## Audio clips and tempo

Audio imports record the song tempo as the clip's source BPM. Changing the song tempo stretches the clip without changing its pitch, live and in renders. Starts and lengths stay in beats, `audio offset` still takes seconds from the original file, and the clip's pitch shift still applies. Use `audio source-tempo c4 125` if the file was made at 125 BPM, or `audio source-tempo c4` to restore native speed. Older clips play at native speed unless you set a source tempo. A live tempo edit on a long file may take time to prepare. To swing a recorded loop, set its source tempo first if needed, then run `fast-forward audio swing c4 --grid 1/16 --amount 60` or click Swing in the audio clip inspector. The edit changes playback, render and measurement, but not the source waveform.

## Worked example: Darker bass

Run this in a fresh folder. Both added tracks start with the same factory bass and play the same note. Copy the patch for `t3` only, measure both tracks, then lower the copy's cutoff and measure again. Expect `t3`'s `centroid_hz` to fall and `t4`'s reading to stay the same. The project patch list should show `darkbass` used only by `t3`.

<!-- run: darker-bass -->
```sh
fast-forward project new song.ffp
fast-forward -p song.ffp track add Bass --patch factory:bass
fast-forward -p song.ffp track add Control --patch factory:bass
fast-forward -p song.ffp clip add t3 0 4
fast-forward -p song.ffp clip add t4 0 4
fast-forward -p song.ffp note add t3 C2 0 2
fast-forward -p song.ffp note add t4 C2 0 2
fast-forward -p song.ffp patch new darkbass --from factory:bass
fast-forward -p song.ffp track patch t3 darkbass
fast-forward -p song.ffp measure --track t3 --json
fast-forward -p song.ffp measure --track t4 --json
fast-forward -p song.ffp block set darkbass filter1.cutoff 120
fast-forward -p song.ffp measure --track t3 --json
fast-forward -p song.ffp measure --track t4 --json
fast-forward -p song.ffp patch list --origin project --json
```
