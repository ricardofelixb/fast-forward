# e18s04: Window EQ editor with pass shapes and the track spectrum

## Requirements
MODIFIED: **Before:** the window's EQ editor (crates/ff-ui/src/patch_panel/effects/eq.rs) has band tabs, a shape picker with three shapes, number fields for frequency, gain and Q, and a 104-pixel plot (`plot`, :88) that draws only one draggable circle per band on a frequency/gain grid. After e18s03 it shows eight tabs and five shapes but no slope field and no curve. Nothing in the window shows what frequencies a track holds. **After:** the editor edits slope, draws the EQ's summed response curve, and draws the selected track's 1/3-octave spectrum behind it, so a person can see where to cut.

- Slope: for a `high_pass` or `low_pass` band, a slope picker (12, 24, 48 dB/oct) replaces the gain and Q fields and sends `Command::InsertEq { …, slope_db }`. Its accessible name is "Band slope".
- Curve: ff-dsp gains `pub fn response_db(bands: &[EqBand], rate: u32, hz: f64) -> f64` beside `EqSettings` (crates/ff-dsp/src/eq.rs), the summed magnitude of the active sections at `hz`. The plot draws it as a polyline over 128 log-spaced points in the accent colour. Pass-band markers sit on the curve at their corner frequency and drag horizontally only (gain stays 0).
- Spectrum: when the editor opens on a track, and after each EQ edit lands, the window asks for `spectrum --track tN` on a background thread (the `SessionHandle` is `Clone`, crates/ff-engine/src/session.rs:158; the result returns through an `mpsc` receiver like `PendingPick`, crates/ff-ui/src/app.rs:108–120). The range is the loop when looping is on, otherwise 64 beats from the playhead, clamped to the song end. A generation counter drops stale replies. The 31 `level_db` values are drawn as muted bars behind the grid, scaled so 0 dBFS reaches the top and −72 dBFS the bottom; null bands draw nothing. While a reading is pending the previous bars stay; a failed reading clears them and shows nothing else (the status line already reports command errors).
- The plot grows from 104 to 140 pixels so the bars and curve stay readable; the effects panel layout keeps fitting at the default window size.
- No new command, parameter or reply field: the skill does not change.

Reason for Depth: the background spectrum request is the only new mechanism; it reuses the existing pending-reply pattern instead of adding an audio-thread analyser (out of scope).

Dependencies: [OK] e18s01 (`spectrum` query), e18s03 (pass shapes, slope). No new crates.

Impact: crates/ff-ui/src/patch_panel/effects/eq.rs (198 lines; plot :88, grid), crates/ff-ui/src/patch_panel/effects.rs (:223 editor selection, pending reply polling), crates/ff-dsp/src/eq.rs (`response_db`), tools/shot/track-effects.scene; ~380 changed lines. Dependents: the patch panel effects view and its keyboard focus order (crates/ff-ui/tests/track_effects.rs, patch_nudge.rs:208). Test gap: no test drives the EQ plot or asserts a drawn curve; nothing tests an async query from the effects panel.

Accepted limits: The spectrum is an offline reading over a range, refreshed on open and after edits, not a running analyser. It shows the same signal `measure --track` reads, so the bars include the EQ being edited. One track at a time; no overlay of a second track or of `clash` ranges in the plot.

## 17. Acceptance
- crates/ff-dsp/tests/eq.rs: `response_db` of a flat EQ is 0 dB at 20 Hz, 1 kHz and 20 kHz; a 24 dB/oct high-pass at 100 Hz reads −3 ± 0.5 dB at 100 Hz and about −24 dB at 50 Hz; a +6 dB peak reads +6 ± 0.1 dB at its centre.
- crates/ff-ui/tests/track_effects.rs: selecting band 1, choosing "High-pass" and slope 48 sends `track insert eq t1 i1 1 --shape high_pass --slope 48` (the stored band shows it); the gain and Q fields are absent for that band and back for a peak; dragging a pass marker vertically leaves gain at 0; after the editor opens on a track with notes, the spectrum reply arrives (poll the harness until the bars' accessible label "Track spectrum" reports 31 bands) and a later edit requests a new one.
- `bash tools/shot.sh track-effects` produces target/shots/track-effects-dark.png and target/shots/track-effects-light.png; the scene adds `ff track insert eq t1 i1 5 --shape high_pass --frequency-hz 120 --slope 24` and shows the curve and spectrum bars in both themes (checked by looking at both pictures).
