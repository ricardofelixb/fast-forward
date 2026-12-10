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

Run `fast-forward plugin preset list t3 --find "soft bass" --json` to browse presets. Each search term must occur in the name, category, collection or features, ignoring case. Use `ref` to identify a preset within this plugin: a file path, `path#load_key` for a preset inside a file, or `plugin#load_key` for a built-in preset. The first listing indexes the plugin's preset files. In a live session, add `--no-wait` and poll until `complete` is true. A plugin without preset discovery reports `supported: false`.

Copy a `ref` from that list and run `fast-forward plugin preset load t3 'plugin#quiet' --json`, substituting your ref. A case-insensitive name also works if it matches just one preset. The reply contains `track`, `plugin`, and the loaded `preset` (`name`, `ref`, `category`, `collection`). In a live session, use `fast-forward undo` to restore the sound you had before loading, including editor tweaks. Loading state may interrupt held notes. Use `-p song.ffp` to load directly on disk. The song keeps the sound in its plugin state, not the preset name or a link to the file. A plugin must support both discovery and loading.

To find a knob by name, run `fast-forward plugin param list t3 --find "filter cutoff" --json`. Each word must occur in the parameter name or module, ignoring case. Add `--automatable` to show only writable, automatable parameters. The list omits hidden parameters and shows values in the plugin's own units. Run `fast-forward plugin param get t3 "Filter/Cutoff" --json` to read one knob by its exact name or `module/name`, ignoring case. If a name is ambiguous, use the module or the numeric ID. IDs are stable within a plugin and also work for hidden parameters. Both commands include unsaved editor tweaks when the instrument is live; with `-p` or without live audio they read the saved state instead.

Set a value in the plugin's own units with `fast-forward plugin param set t3 "Filter/Cutoff" 440`. Add `--text` to let the plugin interpret a value such as `"440 Hz"`. With `--json`, compare the new `param` with `previous.value` and `previous.text`. Sets are undoable, work in `batch`, and are saved in the plugin state. In a live session, Fast Forward captures editor changes before setting a parameter, then loads the edited state into the same instance. Loading state, including on undo or redo, may interrupt held notes. If the plugin rejects the load, Fast Forward reports `clap_state_load` and leaves the edit uncommitted.

`save` captures the current patch of each live CLAP instance that supports state. The bytes live in the project file, not a separate preset. Opening the project restores the patch if the installed plugin accepts it. Live `render` and `measure` use a copy of the current sound without saving it or clearing `dirty`. If an instrument is missing, saving preserves its last stored state; install the instrument before rendering a mix that needs it.

### Qualify Diva on a desktop

Run this check outside CI on a native Wayland desktop with XWayland and the installed Diva resources. Leave the installer link at `~/.clap/u-he/Diva.clap`; don't copy its library elsewhere. The free test synth can't qualify Diva.

1. In an unused session, run `fast-forward plugin list --kind instrument --json` and record Diva's ID. Create `diva-check.ffp` with `fast-forward project new diva-check.ffp`. Find a note track with `fast-forward -p diva-check.ffp track list --json`. Substitute its ID for `t1` and Diva's ID for `ID` below.
2. Run `fast-forward -p diva-check.ffp track plugin t1 ID`, then `fast-forward -p diva-check.ffp note add t1 C4 0 2 --vel 90` and `fast-forward open diva-check.ffp`. Play the phrase and try the armed instrument. Open the editor from the inspector and check mouse drags, menus and redraw while stopped and playing.
3. On Hyprland, check that a fixed-size editor floats at the plugin's size without blank space. In a separate scratch song, assign Diva to two tracks and open both editors. Check whether Diva shares an X11 connection across instances; distinguish Diva's sockets from Fast Forward's two parent-window connections. Verify that both editors receive input and redraw with both open, and that closing either leaves the other responsive.
4. Back in the one-track song, choose a distinct patch and change a named knob. Listen for the change. Close, raise or reopen the editor and confirm the edit remains. Check that `fast-forward status --json` reports `dirty`. Before saving, run `fast-forward render edited.wav` and `fast-forward measure --track t1 --json`. Listen to the WAV and check for a non-null level.
5. Save, quit and reopen the song in a fresh session. Check the patch and knob in the editor, then play the phrase. Save if needed and quit. Run `fast-forward -p diva-check.ffp render reopened.wav` and `fast-forward -p diva-check.ffp measure --track t1 --json` without opening the editor. Check the phrase, edited timbre, beat range and non-silent levels in both exports. Diva's WAV hashes may differ.
6. Record the compositor, XWayland and Diva versions or build, the editor sizing and two-window results, the patch and knob value, and both measurements and listening observations. Don't record proprietary state bytes. Leave Diva acceptance pending if this check has not run or a step fails.

## CLAP effects

Run `fast-forward plugin list --kind effect --json` to find an installed effect's descriptor ID. Add it at the end of a note or audio track's insert chain with `fast-forward track insert add t1 clap --plugin ID`. Replace `ID` with the descriptor ID, not the library filename. Add `-p song.ffp` to edit a project on disk.

Use `fast-forward track insert list t1 --json` to see the insert ID, plugin ID and `state_bytes` without the state itself. Use the insert ID to move, bypass or remove the effect. Find return effect IDs with `mixer --json`. Run `fast-forward plugin show i1` with either effect ID to open or raise its editor in a running session with audio.

Run `fast-forward plugin info i1 --json` to read the plugin's name, vendor, kinds and latency. Pass a track ID for its CLAP instrument. `latency_frames` is the delay reported by the plugin; `buffer_frames` is 64 for a CLAP effect and 0 for an instrument. `latency_ms` is their sum at the project rate, rounded to 0.1 ms. The query reads the live instance when audio is enabled. With `-p` or without live audio, it briefly activates the plugin with its saved state, which can take as long as starting the plugin. Fast Forward reports the delay but does not compensate for it.

With live audio enabled, CLAP inserts and return effects keep ringing after `stop`, seeks and loop wraps. Bypass passes audio through while the effect's tail continues unheard. A missing or incompatible effect passes audio through live. Check `status --json` for its message under `plugin_errors`, keyed by effect ID.

`render` and `measure` restore saved CLAP inserts on the tracks they process. If an effect fails to load, they return `clap_unavailable` with the track, insert, and plugin IDs. Each active effect delays the track and its sends by 64 samples plus the plugin's own latency. Offline automatic tails wait for effects to stop ringing, up to 30 seconds. Use `--tail` to set a fixed duration after the rendered range.

### Return chains

Start with a built-in effect, then append a CLAP effect by descriptor ID:

```sh
fast-forward return add Space --effect reverb
fast-forward return effect add r1 clap --plugin ID
fast-forward return effect bypass r1 reverb1 on
fast-forward return effect move r1 i1 1
```

Replace `r1` and `i1` with the IDs returned by the add commands. CLAP effects use the same ID sequence as track inserts and don't accept `--id`. Move positions count from 1. Use `mixer --json` to see the signal order, bypass flags, and the CLAP effect's `plugin` and `state_bytes`. Bypassed effects pass audio through unchanged. `return effect set` only edits built-in effects. Moving or bypassing a live CLAP return effect keeps its instance and tail. `save` captures its current state; undoing `return effect remove` or `return remove` restores the state captured before removal. `render` and `measure --return r1` process CLAP effects in chain order. A missing or incompatible effect on a fed return fails the render or measurement with `clap_unavailable` and names the return, effect and plugin IDs. Each active CLAP effect delays the wet signal by 64 samples plus its own latency; the dry tracks are not delayed to match. Automatic tails wait for return effects too, within the same 30-second limit.

## Edit a sound

Factory patches are read-only: "is a factory patch. Copy it first". A project patch is shared by every track that uses it. Check `fast-forward patch list` for those tracks before editing; copy the patch if only one track should change.

1. Copy: `fast-forward patch new darkbass --from factory:bass`.
2. Assign only to the track you want to change: `fast-forward track patch t3 darkbass`.
3. Edit: `fast-forward block set darkbass filter1.cutoff 120`. Use `fast-forward blocks` to look up block kinds and their parameters, and `fast-forward patch show darkbass` to check the setting.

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
| Louder or quieter | Read the current setting first. For a track, set an absolute level with `fast-forward track volume t3 -3`. For the whole mix, keep the master fader at 0 dB or below and adjust the limiter's input gain with `fast-forward master limiter on --gain-db 6`. Read `master.limiter_gain_db` in `fast-forward mixer --json`; lower it for a quieter mix. If drive is already at 0 dB, lower the master fader. | Use `fast-forward measure --track t3 --json` for track RMS. Without volume automation, a 3 dB fader change moves the audible track's RMS by 3 dB. For the whole mix, compare `lufs`, `peak_dbfs` and `limiter_reduction_db` in `fast-forward measure --json`. |
| Thicker saw or lead | On an editable saw or square patch, try `fast-forward block set mylead osc1.unison 5`. Start with the default `osc1.spread` of 20 cents across all the copies. Keep unison at 1 on pure sine and organ-style sounds if the detuning makes them sound out of tune. | Listen to the next note after the edit. Compare `peak_dbfs` and `rms_dbfs` over the same range. Unison thickens the sound in mono, not in stereo. |
| Left, right, wider | Pan to move a sound. To widen the sound itself, add `chorus` to a copied patch and route its signal through the chorus into `out.in`. Set `rate` for speed, `depth` for delay variation and `mix` for the wet amount. Or use `fast-forward return effect add r1 chorus` and send the track to `r1`. | Compare `side_to_mid_db` before and after with `fast-forward measure --track t3 --json`. Listen in stereo and check the mono fold-down. |
| Punchier, tighter, pumping | Try `fast-forward track insert add t3 compressor` to tame peaks. For punch, let the initial hit through with a slower attack. For pumping, trigger gain reduction from another track with `fast-forward track insert compressor t3 i1 --threshold-db -22 --detector t1`. | Use `fast-forward track insert list t3` to confirm the settings and detector, then listen to the hits or the ducking against `t1`. |
| More space, echo | Use `fast-forward return add Space`, then `fast-forward return effect add r1 reverb` for space or add `delay` instead for echo. Feed it with `fast-forward send set t3 r1 -12`. For staggered echoes, try `fast-forward return effect set r1 delay1.spread 0.5`. The default `0` leaves both sides at the same delay time. | Use `fast-forward measure --return r1 --json` to check for signal when `t3` is audible, then listen to the tail. |
| Fade, sweep, build | Run `fast-forward automation targets t3 --json` first. With `factory:sub-bass` only `volume` is exposed; `factory:bass` also exposes `filter1.cutoff`. Set points at song beats, e.g. `fast-forward automation set t3 volume 0 0` and `fast-forward automation set t3 volume 32 -60` for a fade. For a sweep, set different cutoff values at the two beats. | Check the points with `fast-forward automation list --json`. Measure early and late ranges for the expected change in level or centroid. |
| Out for a while | Use `fast-forward track mute t3 on`, then `fast-forward track mute t3 off` to bring it back. If it should drop out for specific bars on each play, set a low volume across that beat range with automation and restore the level after it. | Check `muted` in `fast-forward mixer --json`, or the points in `fast-forward automation list --json`, then listen across the change. Track measurements still hear muted tracks. |

For CLAP lanes, read `automation targets <track> --json` for IDs and ranges, then set points with a `param:` target such as `param:1` or `param:Amp/Level`. Use plain values in the parameter's range, not plugin-formatted text such as `200 Hz`. The lane keeps its saved range until cleared. If the plugin cannot be opened, `automation targets` still lists volume and saved lanes for the assigned plugin. Changing the instrument leaves the lane `unresolved` in `automation list`; use its saved ID to list, disable, or clear it. Clear the old lane before using the same parameter ID on a replacement plugin. Enabled CLAP lanes affect live playback, renders and measurements. Compare `measure --track t1 --from 0 --to 4 --json` with the same command over beats 28 to 32 to check a Level ramp. A live `plugin param set` applies immediately, then the lane takes over when it next sends a changed value.

## Check a mix against a reference

Pick a full-groove section from each track, where the bass, drums and main parts are all playing. Skip sparse intros and breakdowns. For example:

```sh
fast-forward -p song.ffp render mix.wav --from 64 --to 128
fast-forward audio measure mix.wav --json
fast-forward audio measure reference.mp3 --from 90 --to 210 --json
```

`render` takes beats; `audio measure` takes seconds from the start of the file. Omit both bounds to measure the whole file. WAV, FLAC, MP3 and Ogg Vorbis files are measured at their own sample rates. Use `audio compare` for render diffs, not for comparing two different songs.

Compare `lufs` for loudness, `centroid_hz` for brightness, and `low_db`, `low_mid_db`, `mid_db` and `high_db` for balance. The four bands are below 100 Hz, 100–500 Hz, 500 Hz–4 kHz and above 4 kHz. Each is in dB relative to that section's full-band RMS, so a less negative value means more of that band relative to the rest of the mix. The filters roll off at 12 dB per octave per edge, so adjacent bands overlap. The same band readings are available from `fast-forward measure` for the mix, a track or a return. Use the differences to guide what you listen for, not as EQ targets.

Compare `side_to_mid_db` for width in those same reports: it measures the left-minus-right RMS relative to the left-plus-right RMS. A less negative value means more side energy relative to mid; a hard-panned mono source reads 0 dB, so check pan before treating a high reading as stereo separation. Silence, identical channels (no side), and exact polarity cancellation (no mid) read `null`.

## What the reading proves

A lower `centroid_hz` means the track got darker by that measure. It doesn't tell you whether it's the bass the user wanted. Report the before and after numbers and ask the user to listen: “The bass centroid fell from X Hz to Y Hz. Is that dark enough, or should the bass keep more bite?”

## Limits

There is no time-stretch. Audio export is WAV only.

On a kit track, open the inspector with `I` and select a pad. Its sound blocks appear below the pad list. From the pad list, press `Tab` to focus the parameters, `Up/Down` to select one and `Left/Right` to adjust it. `Enter` still replaces the pad's sound. Copy a factory kit before editing it; changing a factory pad sound in a project kit asks to copy the patch and reassign that pad. Editing a project patch changes it everywhere the song uses it.

From the CLI, copy a pad's patch, edit the copy and assign it to the pad if you want to change only that hit.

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
