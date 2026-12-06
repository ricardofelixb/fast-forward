# e04s07 — The sampler block

## 1. Story

As an agent making a patch from a recording, I run `ff block add pad sampler`, `ff sample set pad sampler1
~/samples/choir-c4.wav` and `ff block set pad sampler1.key C4`, cable it through an envelope to the output, and the
pad plays the choir across the keyboard, a fifth higher seven semitones up.

## 2. Type, risk, context

- Type: feature. Risk: P0 (voice DSP on the audio thread). BCPs: 8.
- Depends on: e04s04 (pool, cache, `missing_audio`), e04s05 (`audio list`). Can run in parallel with e04s06.
- Shared reference: `specs/epics/e04-audio-clips-and-sampler/architecture.md` §2, §4, §5, §6.

Accepted limits: one sample per block, played once from its start (no loop points, zones or velocity layers);
linear interpolation; stereo samples summed to mono because voices are mono; repitching changes length (no
time-stretch); drum mode is e04s08 (this story accepts `mode` with both values but only `pitched` is tested).

## 3. Context

Blocks are data in `ff-core` (`BlockKind`, `BlockSpec`, `BlockParamType` in `crates/ff-core/src/blocks.rs`) and
compiled per rate in `ff-dsp` (`graph::build(patch, rate)` at `crates/ff-dsp/src/graph.rs:68`, `BlockDsp` in
`crates/ff-dsp/src/blocks.rs`). The sampler is the first block whose parameter is text naming a file. `BlockDsp`
must stay `Copy` (voices are a fixed pool), so the block holds an index into `CompiledPatch::samples: Vec<Arc<Pcm>>`
filled by `graph::build(patch, rate, pool)`, and reads the frames through `NoteFrame` or the voice's sample call.
Because the patch is rebuilt on the session thread when `sample` changes (`Change::Patch`), the audio thread never
looks anything up by name.

`sample set` is a prepared edit like `audio import` (e04s03): `media::prepare` copies the file into `audio/` and
rewrites the argument. The `AudioCache` and pool (e04s04) gain sampler references, and `audio list` (e04s05) and the
`missing_audio` check list them with `patch.block` in `used_by`.

Files touched: `crates/ff-core/src/{blocks.rs, patch.rs, registry.rs, model/document.rs, model/patches.rs}`,
`crates/ff-dsp/src/{blocks.rs, graph.rs, voice.rs, mixer.rs, lib.rs}`, `crates/ff-engine/src/{media.rs, live.rs,
query.rs, session.rs}`, `crates/ff-cli/src/{route.rs, output.rs}`, CLI snapshots, `README.md`.

No new external packages.

### Dependents

- `graph::build` (three callers) and `CompiledPatch`. Tests: `crates/ff-dsp/tests/patch_engine.rs`, `blocks.rs`,
  `effects.rs`, `audition.rs`, `crates/ff-engine/tests/audition.rs` (all must pass unchanged).
- `BlockParamType` is serialized in `ff blocks --json` and validated in `Patch::set_param`
  (`crates/ff-core/src/patch.rs:203`). Tests: `crates/ff-core/tests/blocks.rs`, `patches.rs`; snapshot of `ff blocks`.
- The window's patch panel lists parameters by type (`crates/ff-ui/src/patch_panel.rs`); until e04s09 a `Sample`
  row shows its text and is not editable. Test: `crates/ff-ui/tests/patch_panel.rs`.
- `live_changes` sends `Change::Patch` when a project patch's sampler `sample` changes or when the pool entry of a
  sample changes. Tests: `crates/ff-engine/tests/live_edits.rs`, `realtime.rs`.

## 5. Requirements

#### ADDED: `sampler` block (`ff-core`)

- `BlockKind::Sampler`, catalog name `sampler`, scope `voice`, no inputs, output `out`, parameters `sample`
  (`BlockParamType::Sample { default: "" }`), `mode` (Choice `pitched`, `drum`), `key` (Integer 0–127, default 60;
  `block set` also accepts a note name like `C4`), as in architecture.md §5.
- `set_param` on `sample` accepts `""`, `factory:<name>` with a name in `FACTORY_SAMPLES` (empty until e04s08:
  every `factory:` value fails with `unknown_sample`, `no factory sample "x". Samples: …`), or a relative path
  under the rules of architecture.md §1, else `invalid_command` naming the rule.

#### ADDED: sampler DSP (`ff-dsp`)

- Pitched mode: per output frame, position advances by `(pcm.rate / rate) × 2^((midi - key)/12)` through the
  pool copy (which is already at the output rate, so the first factor is 1), linear interpolation, `(l + r) / 2`.
  Output 0 past the end and for an empty or missing sample. No allocation per note.

#### ADDED: `sample set <patch> <block> <file>` (edit, prepared)

- Copies like `audio import` and sets `<block>.sample`; `factory:<name>` is passed through without copying.
  Fails on a factory patch (`factory_patch`, as `block set` does), a block that is not a sampler
  (`invalid_command`: `osc1 is not a sampler block.`), `project_unsaved` for a file without a project folder, and the
  e04s01 media errors. Reply `{"patch", "block", "sample"}`. Example: `ff sample set pad sampler1 choir.wav`.
- `absolute_file` handles it; `media::prepare` handles it in single commands and batches.

#### MODIFIED: references and missing files

**Before:** `audio list`, `status.missing_audio` and the render check cover audio clips only.

**After:** they also cover the `sample` of every sampler block in project patches and in factory patches used by a
track, with `used_by` entries `patch.block`. Factory references are never listed.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-core/tests/blocks.rs`:

- `ff blocks --json` lists `sampler` with its three parameters; `block add pad sampler` then
  `block set pad sampler1.key C3` stores 48; `block set pad sampler1.sample /abs.wav` fails; `sampler1.sample
  factory:nope` fails with `unknown_sample`; a project with a sampler round-trips through save and load.

Checked by tests in `crates/ff-dsp/tests/sampler.rs` (new, `Pcm` built in the test, pool passed in):

- A 441 Hz sine sample at key 69 played on midi 69 renders 441 Hz; on midi 76 it renders 441 × 2^(7/12) Hz within
  1 Hz (zero-crossing count), and its length is shorter by the same ratio.
- A missing sample renders silence; an empty `sample` renders silence; a stereo sample with only a left channel
  plays at half amplitude.
- `graph::build` with the same patch and pool twice gives the same render.

Checked by tests in `crates/ff-engine/tests/audio_playback.rs`:

- A live session plays a sampler patch on a note track the same as the offline render; `sample set` while playing
  takes effect from the next note; deleting the sample file shows it in `missing_audio` with `pad.sampler1`.
- `crates/ff-engine/tests/realtime.rs` (new case): playing sampler notes and swapping the sample never allocates in
  the callback.

Checked by tests in `crates/ff-cli/tests/audio.rs`:

- `ff -p song.ffp sample set pad sampler1 <fixture>` copies the file and sets the parameter; `ff -p song.ffp
  measure --json` of one note through `sampler → amp → out` is not silent; `audio list` shows `pad.sampler1` in
  `used_by`. Command, help and `blocks` snapshots are updated and reviewed.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=$PWD/target/debug/ff
fx=$PWD/crates/ff-engine/tests/fixtures
tmp=$(mktemp -d)
"$ff" project new "$tmp/song.ffp"
"$ff" -p "$tmp/song.ffp" patch new pad
"$ff" -p "$tmp/song.ffp" block add pad sampler
"$ff" -p "$tmp/song.ffp" sample set pad sampler1 "$fx/tone-stereo.flac" --json | jq -e '.sample == "audio/tone-stereo.flac"'
"$ff" -p "$tmp/song.ffp" blocks --json | jq -e '[.blocks[] | select(.kind == "sampler")] | length == 1'
"$ff" -p "$tmp/song.ffp" audio list --json | jq -e '.files[0].used_by == ["pad.sampler1"]'
rm -rf "$tmp"
```
