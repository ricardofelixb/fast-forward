# e01s06 — Measurements: the agent checks what it cannot hear

## 1. Story

As an agent that cannot hear, I run `ff measure` after a change and read peak, loudness and brightness as
numbers, for the mix or for one track, so that I can confirm "darker" really got darker and that nothing clips.

## 2. Type, risk, context

- Type: feature. Risk: P0. BCPs: 5.
- Depends on: e01s05.
- Shared reference: `specs/epics/e01-fast-forward-v1/architecture.md` §2 and §3.

Accepted limits: five numbers only (peak, RMS, integrated loudness, spectral centroid, clipping); sample peak,
not true peak; no spectrum dump, no per-note analysis, no comparison between two renders (the agent subtracts);
measuring renders the range again each time.

## 3. Context

After e01s05, `crates/ff-dsp/src/render.rs` renders a project or a range to samples. This story adds
`crates/ff-dsp/src/measure.rs`, a pure function over those samples, and the `measure` query command.

Files touched: new `crates/ff-dsp/src/measure.rs`, `crates/ff-dsp/src/render.rs` (render one track alone),
`crates/ff-core/src/registry.rs`, `crates/ff-cli/src/{route.rs, output.rs}`, `AGENTS.md`.

External packages (slopcheck): ebur128 0.1.11 [OK] (MIT, by a GStreamer maintainer, pure Rust), realfft 3.5.1
[OK] on rustfft 6.4.1 [OK].

Verified detail (ebur128 0.1.11 docs): frames are added interleaved or planar ("Add interleaved frames to be
processed") and `EbuR128::loudness_global` returns "global integrated loudness in LUFS". Reference value from EBU
Tech 3341, test case 1: a 1 kHz stereo sine at −23.0 dBFS, in phase on both channels, reads −23.0 LUFS (±0.1).

## 5. Requirements

#### ADDED: `measure(samples, rate) -> Measurement` (`ff-dsp`)

| Field | Meaning |
| --- | --- |
| `duration_s` | length of the measured audio |
| `peak_dbfs` | highest absolute sample, in dB relative to full scale |
| `rms_dbfs` | RMS level over the whole range, both channels |
| `lufs` | integrated loudness (EBU R128); `null` when the audio is shorter than 0.4 s or silent |
| `centroid_hz` | brightness: the magnitude-weighted mean frequency, averaged over 4096-sample Hann windows whose level is above −60 dBFS; `null` when silent |
| `clipped_samples` | samples at or above full scale |
| `silent` | true when the peak is below −90 dBFS |

- Levels of silence are `null`, never `-inf`, so the JSON stays valid.
- The function is pure and deterministic: the same samples give the same numbers.

#### ADDED: `ff measure` (query command)

- `ff measure [--track T] [--from B] [--to B] [--tail S] [--json]`.
- Without `--track` it measures the mix exactly as `ff render` would write it. With `--track t1` it measures that
  track alone, after its patch and volume, even when the track is muted.
- Text output is one aligned line per value with units, for example:

  ```
  duration   6.42 s
  peak      -7.3 dBFS
  rms      -19.8 dBFS
  loudness -17.6 LUFS
  centroid  1840 Hz
  clipped   no
  ```

- JSON output is the table above plus `"scope": "mix"` or `"scope": "t1"` and the measured range in beats.
- A project or range with no notes prints `silent` and exits 0.
- `AGENTS.md` gains a short section: measure before and after a change; lower `centroid_hz` means darker; keep
  `peak_dbfs` under −1; `clipped_samples` must stay 0.

## 17. Acceptance

- `bash tools/check.sh` passes and the pull request's `ci` check is green.
- A 1 kHz stereo sine at 0.5 amplitude measures `peak_dbfs` −6.02 ± 0.05, `rms_dbfs` −9.03 ± 0.05 and
  `centroid_hz` 1000 ± 2 %.
- A 1 kHz stereo sine at −23 dBFS peak measures `lufs` −23.0 ± 0.1.
- White noise measures a `centroid_hz` above 8000; a 100 Hz sine measures below 150.
- Samples that reach 1.0 are counted in `clipped_samples`.
- On a project with a copy of `init`, lowering `filter1.cutoff` from 8000 to 500 lowers
  `ff measure --track t1 --json | jq .centroid_hz`.
- `ff track volume t1 -6` lowers the measured `peak_dbfs` of the track by 6.0 ± 0.1.
- Muting t1 makes the mix `silent` while `ff measure --track t1` still reports a level.
- `ff measure --json` on an empty project prints `"silent": true` and `"lufs": null`.
- `ff commands --json` lists `measure` as a `query`.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
tmp=$(mktemp -d)
p="$tmp/song.ffp"
"$ff" project new "$p"
"$ff" -p "$p" measure --json | jq -e '.silent == true and .lufs == null'
"$ff" -p "$p" track add lead
"$ff" -p "$p" patch new tone --from init
"$ff" -p "$p" track patch t1 tone
"$ff" -p "$p" note add t1 C3 0 4
"$ff" -p "$p" block set tone filter1.cutoff 8000
bright=$("$ff" -p "$p" measure --track t1 --json | jq .centroid_hz)
"$ff" -p "$p" block set tone filter1.cutoff 500
dark=$("$ff" -p "$p" measure --track t1 --json | jq .centroid_hz)
jq -en --argjson b "$bright" --argjson d "$dark" '$d < $b'
"$ff" -p "$p" measure
rm -rf "$tmp"
```
