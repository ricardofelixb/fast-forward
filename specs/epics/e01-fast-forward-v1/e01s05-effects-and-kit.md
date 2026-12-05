# e01s05 — Effects, a factory kit and render options

## 1. Story

As an agent, I add drive, delay and reverb to a patch, start from a small kit of ready patches instead of an empty
one, move patches between projects as files, and export exactly the range, sample rate and bit depth I am asked
for.

## 2. Type, risk, context

- Type: feature. Risk: P0. BCPs: 5.
- Depends on: e01s04.
- Shared reference: `specs/epics/e01-fast-forward-v1/architecture.md` §4.

Accepted limits: three effects only (chorus and others are deferred); effect parameters cannot be modulated by
cables; effects belong to a patch, so there are no sends, buses or master effects; six factory patches.

## 3. Context

After e01s04 a patch is a graph of voice blocks ending at `out.in`, summed mono per track in
`crates/ff-dsp/src/mixer.rs`. This story adds track-scope blocks that run once per track after the voice sum.

Files touched: `crates/ff-core/src/{blocks.rs, patch.rs, command.rs, registry.rs}`, new
`crates/ff-dsp/src/blocks/{drive.rs, delay.rs, reverb.rs}`, `crates/ff-dsp/src/{graph.rs, mixer.rs, render.rs}`,
new `patches/{warm-pad,sub-bass,pluck,lead,keys}.json`, `crates/ff-cli/src/{route.rs, output.rs}`.

No new external packages. hound 3.5.1 already writes 16-bit and 24-bit integer WAV (`SampleFormat::Int`).

## 5. Requirements

#### ADDED: Track blocks (`ff-core` catalog, `ff-dsp`)

| Kind | Parameters (default; range) |
| --- | --- |
| `drive` | `amount` 0.3 (0–1); `mix` 1 (0–1) |
| `delay` | `time` 0.3 s (0.01–2); `feedback` 0.35 (0–0.95); `mix` 0.25 (0–1) |
| `reverb` | `size` 0.5 (0–1); `damp` 0.5 (0–1); `mix` 0.25 (0–1) |

- Each has one input `in` and one output `out`, stereo. The catalog marks them `"scope": "track"`.
- A cable from a voice block into a track block (or into `out.in`) carries the sum of all voices.
- A cable from a track block into a voice block is refused, with a message that explains the two scopes.
- `drive` is a soft saturator with level compensation, so raising `amount` adds harmonics without a large jump
  in loudness. `delay` and `reverb` keep `mix` 0 fully dry. All three stay below 1.0 peak for a full-scale input
  at any parameter setting, and none allocates in `process`.
- With no tail given, a render now runs until every voice has finished and the mix has stayed below −90 dBFS for
  100 ms, capped at 30 s.

#### ADDED: Factory kit

- `patches/warm-pad.json`, `sub-bass.json`, `pluck.json`, `lead.json`, `keys.json`, embedded beside `init`,
  read-only, listed by `ff patch list` with `factory` in the origin column.
- Each uses only catalog blocks, validates, and gives a usable level: a C major triad at velocity 100 peaks
  between −18 and −3 dBFS.
- Characters that tests can check: `sub-bass` has the lowest spectral centroid of the kit and `lead` the highest;
  `warm-pad` reaches full level slower than `pluck`; `pluck` has decayed by 20 dB one second into a held note.

#### ADDED: Patch files

- `ff patch export <patch> <file>` writes one patch as JSON with `"format": "fast-forward-patch"` and
  `"format_version": 1`. A session command; it does not change the project.
- `ff patch import <file> [--as <name>]` adds it to the project as one undo step. It fails when the name is taken
  and suggests `--as`.

#### ADDED: Render options

- `ff render <out.wav> [--from B] [--to B] [--tail S] [--rate 44100|48000|96000] [--bits 16|24|32f]`.
  Defaults: the whole project, automatic tail, 48000, 32f.
- A range render plays from beat 0 internally and keeps the range, so notes and tails that begin before `--from`
  sound as they would in the full render.
- 16-bit and 24-bit output clamps samples to full scale and reports how many were clamped.
- `render --json` prints `{"file","duration_s","rate","bits","peak_dbfs","clipped_samples"}`.

## 17. Acceptance

- `bash tools/check.sh` passes and the pull request's `ci` check is green.
- `ff blocks --json` lists nine kinds; three have `"scope": "track"`.
- Adding `reverb` after `amp1` in a copy of `init` makes a one-beat note's render longer than without it, and
  `mix` 0 gives the same samples as no reverb block.
- `delay` with `time` 0.5 and `feedback` 0 produces one echo 0.5 s after the note onset, within 1 ms.
- Raising `drive.amount` from 0 to 1 on a sine patch raises the energy above the fundamental and changes RMS by
  less than 3 dB.
- `ff -p song.ffp cable add pad reverb1.out filter1.in` exits 1 and explains voice and track scope.
- `ff patch list` shows six factory patches; each renders a triad inside the level window; the centroid and
  envelope characters hold.
- `ff patch export pad pad.json` then `ff -p other.ffp patch import pad.json` gives `other.ffp` an equal patch;
  importing again fails and suggests `--as`.
- `ff render out.wav --from 4 --to 8 --tail 0 --rate 44100 --bits 24` yields a 44 100 Hz 24-bit file lasting four
  beats, and its samples match the same span of a full render at that rate within 24-bit rounding.
- All earlier end-to-end tests still pass.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
tmp=$(mktemp -d)
p="$tmp/song.ffp"
"$ff" blocks --json | jq -e '[.blocks[] | select(.scope == "track")] | length == 3'
"$ff" project new "$p"
"$ff" -p "$p" track add pad --patch warm-pad
"$ff" -p "$p" note add t1 C3 0 4
"$ff" -p "$p" patch new wet --from init
"$ff" -p "$p" block add wet reverb
"$ff" -p "$p" cable remove wet amp1.out out.in
"$ff" -p "$p" cable add wet amp1.out reverb1.in
"$ff" -p "$p" cable add wet reverb1.out out.in
"$ff" -p "$p" patch export wet "$tmp/wet.json"
"$ff" -p "$p" render "$tmp/a.wav" --from 0 --to 4 --tail 0 --rate 44100 --bits 24 --json | jq -e '.rate == 44100 and .bits == "24"'
ffprobe -v error -show_entries stream=codec_name,sample_rate -of csv=p=0 "$tmp/a.wav" | grep -qx 'pcm_s24le,44100'
! "$ff" -p "$p" cable add wet reverb1.out filter1.in
rm -rf "$tmp"
```
