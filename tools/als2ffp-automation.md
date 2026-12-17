# Importing Live automation

`als2ffp.py` imports Arrangement fader and pan envelopes as editable Fast Forward lanes. It folds group faders and speakers into their member tracks and combines top-level Utility (`StereoGain`) gain with those faders when the device is active. It also imports master volume. Utility processing other than gain and mute is not reproduced here, and moving gain to the fader does not preserve gain staging through effects or sends. Utility in legacy mode or inside a rack is not folded into the track fader.

Live's initial value holds until the first timed event; real negative-time events can still affect the value at beat zero. At duplicate times, the first value ends the preceding ramp and the last starts the next one. Boolean and enum changes hold their old value until the tick before the change. Fast Forward has one value per tick, so sharp jumps take one tick (1/960 beat). Events that round to the same tick keep the last outgoing value. A constant Speaker state becomes the track's mute state. A speaker switch during playback is approximated by the volume lane: -60 dB is the lower limit, not silence.

## Calibrate a native instrument control

First assign the track a native patch using `--patch-map`. Run once without an automation map to find the exact Live track ID, device ID, and parameter name in the manifest. Create a local JSON array for `--automation-map`, for example:

```json
[
  {
    "source_track_id": "7",
    "source_device_id": "2",
    "source_parameter_name": "Tone",
    "target": "filter1.cutoff",
    "interpolation": "exponential",
    "calibration": [[0, 100], [1, 8000]]
  }
]
```

The numbers are examples, not a known plug-in scale. Each pair is `[raw Live value, Fast Forward value]`; use increasing raw values and choose output values in the target's units. For example, `filter1.cutoff` uses Hz, `env1.decay` uses seconds, and `env1.sustain` uses a fraction from 0 to 1. Interpolation between calibration anchors is linear by default. `exponential` uses equal output ratios and requires positive outputs. The converter does not extrapolate or infer a plug-in scale. An integer destination needs boolean or enum source events and an exact output anchor for each state. Names match exactly, including whitespace; give `source_target_id` when the name and device ID alone would be ambiguous.

Set `FAST_FORWARD` to the current executable if it is not on `PATH`. The converter checks available controls and bounds on the assigned patch via CLI automation discovery. It samples Live curves and scale conversions in the destination's interpolation space. Interior probes target 0.025 dB for gain, 0.001 for pan, and about 0.25% for exponential patch controls (at most 0.0005 native units for linear patch controls). These are sampling tolerances, not a guarantee between probes or across a quantized jump. To inspect a mapped value, run `fast-forward -p song.ffp --json automation list t1 --at 4`.

## Read the manifest locally

The `automation` section of `NAME.manifest.json` counts source envelopes and events, mapped and unmapped items, and editable lanes. Each envelope retains its original event tags and attributes, source track ID, device identity, parameter name and target ID where available. Each lane lists its approximations, including clipping, timing collisions and sampling. If a segment reaches the sampling limit before meeting the tolerance, the lane keeps its timing anchors and the manifest counts the affected segments under `sampling_limited_segments`. A mapped envelope can contribute to a static mute rather than an editable lane. Unsupported targets, clip-relative envelopes and uncalibrated plug-in scales remain in the manifest; they are not silently converted. Keep this manifest and local mapping files out of version control: they can contain private project and device names.
