# e04s08 — Drum mode and the factory kit

## 1. Story

As an agent writing a beat, I run `ff track add beat --patch drums` and add notes on C2 and D2, and I hear a kick
and a snare from real samples; to use my own kick I copy the kit with `ff patch new mykit --from drums` and run
`ff sample set mykit kick ~/samples/kick.wav`.

## 2. Type, risk, context

- Type: feature. Risk: P1. BCPs: 5.
- Depends on: e04s07. Can run in parallel with e04s06 and e04s09.
- Shared reference: `specs/epics/e04-audio-clips-and-sampler/architecture.md` §5.

Accepted limits: the factory samples are synthesized by Fast Forward itself (their origin and licence are then
clear), not recorded drums; eight sounds on General MIDI keys; no choke groups (the open hat does not stop when the
closed hat plays); velocity scales level only; the samples add about 900 KB to the repo and the binary.

## 3. Context

e04s07 made the sampler with a `mode` choice; this story makes `drum` mode work and ships a kit that uses it.
In drum mode a sampler plays only on its `key`, at the original speed, to the end of the sample whatever the
note length: `CompiledPatch`'s release becomes the longest drum sample's length and the patch's 5 ms `fade`
(`crates/ff-dsp/src/graph.rs:156`) stays off when every voice block is a drum sampler, so a short note does not
cut a long cymbal.

Factory samples are files in `samples/` at the repo root, embedded in ff-engine with `include_bytes!` and placed in
every `AudioCache` under `factory:<name>`; their names live in `ff_core::FACTORY_SAMPLES` so core can validate
`factory:` values without the bytes. The factory patch `patches/drums.json` joins the factory patches loaded in
`crates/ff-core/src/patch.rs` (the `LazyLock<[Patch; 6]>` becomes 7).

Files touched: `samples/*.wav` (new), `tools/factory-samples.sh` (new), `patches/drums.json` (new),
`crates/ff-core/src/{patch.rs, blocks.rs, lib.rs}`, `crates/ff-dsp/src/{blocks.rs, graph.rs}`,
`crates/ff-engine/src/{media.rs, query.rs}` (every pool, live or for `render`/`measure`, holds the factory
samples), `README.md`, snapshots that list factory patches.

No new external packages.

### Dependents

- Factory patch list in `crates/ff-core/src/patch.rs`. Tests: `crates/ff-core/tests/patches.rs`,
  `crates/ff-dsp/tests/factory_kit.rs`, `crates/ff-cli/tests/patches.rs`, `effects_and_kit.rs` and any snapshot of
  `ff patch list`.
- `CompiledPatch` release and `fade` in `crates/ff-dsp/src/graph.rs`. Tests: `crates/ff-dsp/tests/patch_engine.rs`,
  `crates/ff-engine/tests/live_notes.rs` (voice stealing and release).
- `crates/ff-dsp/tests/factory_kit.rs` renders every factory patch through `ff_dsp::render` with an empty pool, so
  `drums` there is silent: that test skips patches whose blocks are all samplers, and the new test below renders
  `drums` through ff-engine with the factory pool.

## 5. Requirements

#### ADDED: drum mode (`ff-dsp`)

- A `drum` sampler outputs only when `midi == key`, at step 1 (pool copy at the output rate), ignoring note-off.
  `CompiledPatch` release is at least the longest drum sample's frames; `fade` is off for a patch whose voice
  sources are all drum samplers.

#### ADDED: factory samples and kit

- `samples/kick.wav`, `rim.wav`, `snare.wav`, `clap.wav`, `closed-hat.wav`, `low-tom.wav`, `open-hat.wav`,
  `high-tom.wav`, made by `tools/factory-samples.sh` as in architecture.md §5 and committed.
- `FACTORY_SAMPLES` lists the eight names; `factory:<name>` is now valid in `sample`.
- `patches/drums.json`: blocks `kick`, `rim`, `snare`, `clap`, `closed-hat`, `low-tom`, `open-hat`, `high-tom`
  (drum mode, keys 36, 37, 38, 39, 42, 45, 46, 50) summed into an `amp` whose `cv` takes `note.vel`, then to the
  output. Its `ff patch show drums` lists them in that order.

#### MODIFIED: Documents

**Before:** README lists six factory patches.

**After:** README lists `drums` with its key map and says how to make a kit from your own samples with
`patch new --from drums` and `sample set`.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-dsp/tests/sampler.rs`:

- A drum sampler at key 38 is silent on 37 and 39 and plays on 38 at the original pitch; a 10 ms note plays the
  whole 0.5 s sample; a second hit while the first rings starts a second voice.

Checked by tests in `crates/ff-engine/tests/factory_drums.rs` (new):

- Each of the eight samples decodes from the embedded bytes, is at most 0.6 s, not silent, peaks below -1 dBFS.
- The `drums` patch renders a note on each of the eight keys, each not silent; kick (C2) has a lower spectral
  centroid than the closed hat (F#2); a note on C4 is silent.
- `patch new mykit --from drums` then `sample set mykit kick <fixture>` replaces only the kick.

Checked by `crates/ff-core/tests/patches.rs`: `drums` is a factory patch, read-only, and `factory:kick` is a valid
`sample` value while `factory:cowbell` is not.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=$PWD/target/debug/ff
tmp=$(mktemp -d)
"$ff" project new "$tmp/song.ffp"
"$ff" -p "$tmp/song.ffp" track add beat --patch drums
"$ff" -p "$tmp/song.ffp" clip add t1 0 4
"$ff" -p "$tmp/song.ffp" note add t1 C2 0 0.25
"$ff" -p "$tmp/song.ffp" note add t1 D2 1 0.25
"$ff" -p "$tmp/song.ffp" measure --json | jq -e '.peak_dbfs > -30 and .clipped_samples == 0'
for s in kick rim snare clap closed-hat low-tom open-hat high-tom; do test -f "samples/$s.wav"; done
rm -rf "$tmp"
```
