# Convert and repair a Live 11 arrangement

Use an installed `fast-forward` and Python 3.10+ (`python3` on PATH). Audio needs `ffmpeg` and `ffprobe`; time stretching or warped pitch shifts beyond one octave also need `rubberband`. You do not need Ableton, a checkout, or a Fast Forward session to convert. Import translates the arrangement, not the sound of Live or its plugins.

## Convert to a fresh destination

```sh
fast-forward import ableton 'Live Project/Demo Set.als' --out 'Conversion 01' --json
```

Without `--name`, the set's filename stem is the output basename. Without `--project-dir`, the importer uses the folder containing the set. If the set is in a subfolder, pass the actual Live project root. Add `--search-dir DIR` once per folder you want searched, for example `--project-dir 'Live Project' --search-dir 'Recovered Samples' --search-dir 'Original Freezes'`. Use only the folders you intend to search. Relative paths start at your working directory. Don't pass `-p` to import.

Keep the returned `project` (`.ffp`), `manifest` (`.manifest.json`) and any `audio/` bundle together. The importer never writes over an existing project or manifest. If an import has reserved the output name, wait for it to finish or use a fresh name or directory. Use a fresh destination after an interrupted import. A nonzero exit is a failure, not a playable result. Read the failure manifest if one is returned; fix the cause and use a fresh output directory or name. Keep sets, maps and manifests local: manifests can contain source names, paths and envelope data.

## Work from the manifest

Read `tracks` and join `source_track_id` to `track_id`. Group `issues`, `automation.envelopes` and `mix_effects.diagnostics` by source track, using `source_clip_id` where present. Some rows are for groups, returns or master rather than an editable track. Read the result with `fast-forward -p 'Conversion 01/Demo Set.ffp' track list --json`, `clip list --json` and `mixer --json` (use the same `-p` prefix). Re-read IDs after changing track order. Counts are diagnostics, not counts of unique files or effects, and zero counts do not prove a sound match.

- **Missing or ambiguous audio:** recover the actual file, check it against the source path and clip duration, then retry into a fresh destination with the correct roots. If several candidates match, narrow the roots or arrange a separate unambiguous media folder; don't guess. If the user has already edited the first conversion, keep it. For a confirmed gap, `fast-forward -p 'Conversion 01/Demo Set.ffp' audio import 'recovered.wav' --track t2 --start 16 --length 4` places a file on an audio track. Check timing, trim, gain and warp against the source; manual import doesn't restore those Live settings.
- **Silent note tracks:** keep the imported notes. Use `patch list --json` to find a native sound, then `track patch` to assign it, as below. A first-pass `--patch-map patches.json` accepts an object like `{"42":"factory:sub-bass"}` keyed by **Live** track ID. Or run `fast-forward plugin list --kind instrument --json` (trusted plugin roots only), then `fast-forward -p 'Conversion 01/Demo Set.ffp' track plugin t1 ID` with an available descriptor ID. Live plugin state and presets aren't carried over. Use `plugin param list t1 --json` to discover exposed controls. If neither replacement fits, ask for a reference or freeze rather than calling it recovered.
- **Mix and effects:** read the manifest's unsupported routing and approximations before adding anything. Inspect `mixer --json` and `track insert list t1 --json`. Use the [sound and mix guide](sound-and-mix.md) for native or available CLAP inserts and returns. Don't recreate an effect twice if it was already approximated. Flattened groups, send taps, bypass changes, warp, clip envelopes and fades can differ or be missing even when the project loads.

For this example, `Demo Set.als` has one silent MIDI bass track. Choose the patch for the actual track's role, not by copying the example's ID or sound.

<!-- run: convert-and-repair -->
```sh
fast-forward import ableton 'Demo Set.als' --out converted --json
fast-forward -p 'converted/Demo Set.ffp' track list --json
fast-forward -p 'converted/Demo Set.ffp' track patch t1 factory:sub-bass
fast-forward -p 'converted/Demo Set.ffp' state --json
fast-forward -p 'converted/Demo Set.ffp' listen --track t1 --from 0 --to 4 --tail 0 --out repaired-t1.wav --json
```

## Check automation against its destination

Run `fast-forward -p 'Conversion 01/Demo Set.ffp' automation targets t1 --all --json`. Check which controls exist, their units and bounds, and whether they can be automated. Read `automation list t1 --target filter1.cutoff --at 16 --json` with the same `-p` prefix to check an actual lane at a transition. Check more than one beat: onset, endpoints, and the curve between them. A disabled or unresolved lane isn't proof of discrete motion in a render.

To try an explicit **native patch** mapping, use `--patch-map patches.json --automation-map automation.json` when converting into a new destination. Take IDs and exact parameter names from `automation.envelopes` in the first manifest. Example rule, not a calibration to reuse blind:

```json
[{"source_track_id":"42","source_device_id":"5","source_parameter_name":"Tone","source_target_id":"41","target":"filter1.cutoff","interpolation":"exponential","calibration":[[0,100],[1,6400]]}]
```

Omit `source_target_id` only when the track/device/name identifies one envelope. Anchors are `[raw Live value, native value]`; use measured or documented correspondences. Keep raw values strictly increasing and cover the source manual value and event range (no extrapolation). Native values must fit the discovered bounds; exponential interpolation needs positive native values. Use `linear` where appropriate. Check the new manifest's `automation.lanes` for the calibration, clamping, sampled curves and rounding, and `automation.envelopes` for what remains unmapped and why. If the user has edited the project, check the trial separately and use `automation set` or `automation move` on verified targets in the edited project, preserving points outside the intended passage. For CLAP, use discovered automation targets and the plugin's own units; the import map does not map to CLAP.

## Compare, adjust, and report

1. Use a user-supplied original export or freeze, not an arbitrary replacement. Align reference and render at the same song beat, tempo, duration, channel layout and sample rate. Account for leading silence, clip offsets and tails. Compare like with like: a dry or frozen stem with a track pass at the corresponding point in the signal chain; a full export with a full mix. Track listening bypasses the master and doesn't include shared returns; test those in the full mix.
2. Save comparisons to unused scratch filenames. For example, in a set with a drop at beat 32, use `fast-forward -p 'Conversion 01/Demo Set.ffp' listen --track t1 --from 24 --to 40 --tail 0 --out track-drop.wav --json` and `fast-forward -p 'Conversion 01/Demo Set.ffp' render mix-drop.wav --from 24 --to 40 --tail 0`. Supply references cut over that same window. For example, `fast-forward -p 'Conversion 01/Demo Set.ffp' audio compare reference-drop.wav mix-drop.wav --from 24 --window 4 --json` reports differences by beat window; also check a steady section before and after the drop. Use `fast-forward audio measure reference-drop.wav --json` and the same command for `mix-drop.wav` to read `rms_dbfs` over matching, audible windows. If the render is 3 dB louder, try `ffmpeg -n -i mix-drop.wav -af volume=-3dB -c:a pcm_f32le mix-drop-matched.wav`. Change only the scratch listening copy or playback level, not the original or project. Measure the matched copy again for clipping.
3. Send the aligned, level-matched files to an audio-capable tool when available. Listen for entrances, balances, transitions, movement and effect tails, as well as the steady sections. Meters and spectral comparisons can localize differences but don't tell you how the passages sound. If no reference or no audio tool is available, say what wasn't checked and offer the files for review. Never claim identical sound or hearing without evidence.
4. Change one thing at a time and rerender the same range. Check `status --json` before editing; if the target is already open, use the live session instead of `-p`, and preserve the user's unsaved work. Use the [live A/B workflow](session.md#leave-mix-edits-ready-for-ab-review) when applicable. Never reconvert over a repaired song.

Report by track and passage: **automatic** (translated without manual changes), **repaired** (specific gaps fixed and verified), **approximated** (substitutions or differences still present), and **unresolved** (missing source, unsupported behavior or unverified match). Include the manifest and comparison file paths, and state whether evidence is from inspection, measurement or actual listening.
