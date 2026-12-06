# e04s01 — Decode audio files

## 1. Story

As an agent about to put a recording into a song, I run `ff audio info take.flac --json` and get its format,
channels, rate and length, so that I know Fast Forward can read the file before I import it.

## 2. Type, risk, context

- Type: feature. Risk: P1. BCPs: 5.
- Depends on: nothing. Can run in parallel with e04s02.
- Shared reference: `specs/epics/e04-audio-clips-and-sampler/architecture.md` §3, §7, §10.

Accepted limits: WAV, FLAC, MP3 and Ogg Vorbis only (no AIFF, AAC, Opus, ALAC); at most two channels; files
longer than 20 minutes are refused; the whole file is decoded into memory; MP3 length is the decoded frame count
(no gapless trimming of encoder padding).

## 3. Context

Fast Forward reads WAV only for its own tests (`hound`, already a workspace dependency). This story adds the
decoding layer every later story uses: a new module `crates/ff-engine/src/media.rs` that sniffs the format,
decodes to stereo `f32` at the file's own rate, and resamples to a session rate with rubato. `ff-dsp` gets the
plain data type `Pcm` in a new `crates/ff-dsp/src/audio.rs` so the mixer can later hold decoded audio without
depending on decoders. One query, `audio info`, exposes the probe.

The crates were chosen in `scope.yaml` (decision on decoders): symphonia is MPL-2.0 and fails `deny.toml`;
`claxon 0.4`, `nanomp3 0.2`, `lewton 0.10` and `rubato 5.1` pass `cargo deny --locked check` as added.

Files touched: `Cargo.toml` (`[workspace.dependencies]`), `crates/ff-engine/Cargo.toml`,
`crates/ff-engine/src/{lib.rs, media.rs, query.rs}`, `crates/ff-dsp/src/{lib.rs, audio.rs}`,
`crates/ff-core/src/registry.rs` (one entry), `crates/ff-cli/src/{route.rs, output.rs}`, `Cargo.lock`,
`crates/ff-engine/tests/fixtures/`, CLI snapshots, `README.md`.

New external packages (workspace dependencies, `major.minor`): `claxon = "0.4"` (Apache-2.0), `nanomp3 = "0.2"`
(MIT OR Apache-2.0), `lewton = "0.10"` (MIT OR Apache-2.0), `rubato = "5.1"` (MIT OR Apache-2.0, default
features). `hound` moves from a dev-dependency to a normal dependency of ff-engine if it is not one already.
Run the `deny` step after adding them.

### Dependents

- `crates/ff-engine/src/query.rs` `handles()` and `execute()`: one new arm each; every existing query is
  unchanged. Tests: `crates/ff-cli/tests/commands.rs` (catalog snapshot).
- `crates/ff-cli/src/route.rs` `absolute_file`: gains `Command::AudioInfo`. Tests: `crates/ff-cli/tests/patches.rs`
  covers the existing file arguments.
- Snapshots: `crates/ff-cli/tests/snapshots/commands__commands_text.snap`, `commands__commands_json.snap`,
  `cli__help.snap`.

## 5. Requirements

#### ADDED: `pub struct Pcm` in `crates/ff-dsp/src/audio.rs`

- `pub struct Pcm { pub rate: u32, pub frames: Box<[[f32; 2]]> }`, re-exported from `ff_dsp`. Stereo frames,
  samples in -1..1. `Pcm::seconds(&self) -> f64`.

#### ADDED: `crates/ff-engine/src/media.rs`

- `pub fn probe(path: &Path) -> Result<AudioInfo, MediaError>` reads headers only where the format allows (WAV,
  FLAC, Ogg) and decodes MP3 to count frames.
- `pub fn decode(path: &Path) -> Result<Pcm, MediaError>` at the file's rate: mono copied to both channels,
  integers scaled by `1 / 2^(bits-1)`.
- `pub fn resample(pcm: &Pcm, rate: u32) -> Pcm` with rubato's FFT resampler over the whole file; equal rates
  return a copy. Output length is `round(frames × rate / pcm.rate)`.
- Format detection by content (`RIFF…WAVE`, `fLaC`, `OggS`, `ID3` or an MPEG frame sync `0xFFE` in the first
  bytes), then by extension (`.wav`, `.flac`, `.mp3`, `.ogg`, `.oga`).
- `MediaError` maps to `CommandError` codes: `unsupported_audio` (message
  `kick.aiff is not a WAV, FLAC, MP3 or Ogg Vorbis file.`, hint `Convert it to WAV or FLAC first.`; also for
  more than two channels: `kick.wav has 6 channels; Fast Forward reads mono and stereo.`), `unreadable_audio`
  (message `cannot read kick.flac: <decoder message>`), `audio_too_long` (`take.wav is 25 minutes long; the
  limit is 20 minutes.`), and `audio_not_found` for a missing path (message `audio file missing.wav was not
  found.`, hint `Check the path to the audio file.`).
  Messages name the file by its file name only, never an absolute path.

#### ADDED: `audio info <file>` (query)

- Works with `-p`, live and with no project (`needs_app` false). Reply
  `{"file": "tone.flac", "format": "flac", "channels": 2, "rate": 44100, "frames": 22050, "seconds": 0.5}`;
  `file` is the file name. Text: `tone.flac  FLAC  stereo  44100 Hz  0.50 s`.
- `absolute_file` in `crates/ff-cli/src/route.rs` makes the argument absolute before it leaves the client.
- Example: `ff audio info drums/kick.wav --json`.

#### ADDED: test fixtures

- `crates/ff-engine/tests/fixtures/tone-mono.wav`, `tone-stereo.flac`, `tone-stereo.mp3`, `tone-stereo.ogg`:
  440 Hz sine, 0.5 s, 44.1 kHz, -6 dBFS, each under 30 KB, made once with ffmpeg; the exact commands go in
  `crates/ff-engine/tests/fixtures/README.md`. Add them to `typos` excludes only if `typos` flags them.

#### MODIFIED: Documents

**Before:** the README lists no audio commands.

**After:** the README command table lists `audio info` with the four formats.

## 17. Acceptance

`bash tools/check.sh` passes (including `deny` and `shear`) and the pull request's `ci` check is green.

Checked by tests in `crates/ff-engine/tests/media.rs` (new):

- Each fixture probes to the right format, channel count, rate 44100 and 0.5 s within 30 ms (MP3 padding).
- Each fixture decodes to stereo; the RMS of each channel is within 1 dB of a 440 Hz sine at -6 dBFS; the mono WAV
  has equal channels.
- A 16-bit and a 24-bit WAV written by the test with hound decode to the same samples within 1e-4.
- `resample` of the FLAC fixture to 48000 Hz gives `round(22050 × 48000 / 44100)` frames and its RMS stays
  within 0.5 dB; to 44100 Hz it returns the same frames.
- A text file named `x.wav` fails with `unreadable_audio`; a file named `x.aiff` with random bytes fails with
  `unsupported_audio`; a 6-channel WAV fails with `unsupported_audio` naming 6 channels; a missing path fails
  with `audio_not_found`.
- A WAV header declaring 21 minutes at 8 kHz fails with `audio_too_long` without decoding the body.

Checked by tests in `crates/ff-cli/tests/audio.rs` (new):

- `ff audio info <fixture> --json` for the FLAC fixture matches the reply above; the text form is pinned by a
  snapshot; `ff audio info` of a relative path works from another working directory.
- `ff commands --json` lists `audio info`; command and help snapshots are updated and reviewed.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
fx=crates/ff-engine/tests/fixtures
for f in tone-mono.wav tone-stereo.flac tone-stereo.mp3 tone-stereo.ogg; do
  "$ff" audio info "$fx/$f" --json | jq -e '.rate == 44100 and .seconds > 0.45 and .seconds < 0.55'
done
"$ff" audio info "$fx/tone-stereo.flac" --json | jq -e '.format == "flac" and .channels == 2'
! "$ff" audio info Cargo.toml
```
