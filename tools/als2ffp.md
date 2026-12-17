# Import a Live 11 arrangement

Use Python 3.10 or later. Audio needs `ffmpeg` and `ffprobe`. Time stretching
and warped clip pitch shifts beyond one octave also need `rubberband`.

```sh
python3 tools/als2ffp.py SET.als PROJECT_DIR OUT_DIR NAME [SEARCH_DIR ...]
FAST_FORWARD=/path/to/fast-forward python3 tools/als2ffp.py SET.als PROJECT_DIR OUT_DIR NAME --patch-map patches.json
```

`PROJECT_DIR` is the original project folder. The importer checks the full
relative path under it and under each explicit search folder. It also checks
absolute references that resolve inside those folders. Multiple matching files
at these exact locations are reported as ambiguous. Fallback names ignore case
and whitespace. A different extension needs a unique match within 50 ms of the
recorded duration. An exact lossy file reference with a matching byte size
allows up to 250 ms of decoder difference. The manifest records that adjustment.

The importer stages fresh media for each run. It writes `NAME.ffp`, referenced
WAVs under `audio/`, and `NAME.manifest.json`. Use a new output name for each run
and keep the project with its audio folder. Read the manifest even when the
command succeeds. Missing or ambiguous media leave gaps, and genuine overlaps
stop conversion. Keep the manifest, patch map, media and project out of version
control. The manifest links original track IDs to Fast Forward track IDs.

The patch map is a local JSON object such as `{"42": "factory:sub-bass"}`.
Use references from `fast-forward patch list`, including portable library
sounds. Unmapped MIDI tracks keep their notes on a silent patch. The importer
never reads device state into a Fast Forward patch.

The importer splits clip loops into editable passes on the 960 PPQ grid. For
unwarped transposed clips, it resamples the WAV to preserve both pitch and
playback speed and adjusts the offsets and loops to match. It imports editable
fader and pan automation and flattens gain and mute only for groups in a track's
audio path. A track routed directly to Master skips its folder's mixer. See
[Importing Live automation](als2ffp-automation.md) for calibration and diagnostics.

The importer uses one song tempo and approximates Live's warp and automation
curves. It imports only notes that start within the visible clip passes. Session
clips, custom output routing, device chains, sends, returns, fades, and other
automation are not translated.

Run the synthetic tests with the current Fast Forward binary to also check
that the converted projects load and play through its CLI:

```sh
FAST_FORWARD=/path/to/fast-forward python3 -B -m unittest discover -s tools -p test_als2ffp.py
```
