# e01s08 — Real-time playback on PipeWire

## 1. Story

As a person at the desk, I hear the project through the audio interface: `ff play`, `ff stop`, a loop and a tempo,
and when the agent changes a note or turns a filter down while it plays, I hear the change at once, without
clicks.

## 2. Type, risk, context

- Type: feature with an external integration (PipeWire through cpal). Risk: P0. BCPs: 8.
- Depends on: e01s07.
- Shared reference: `specs/epics/e01-fast-forward-v1/architecture.md` §3 (audio output), §4 and §5.

Accepted limits: the app plays on the PipeWire default output and has no device picker; one tempo for the whole
project; adding or removing a block or cable, or giving a track another patch, cuts that track's sounding notes
with a 10 ms fade (value changes do not); no latency compensation setting; no level meters.

## 3. Context

After e01s07 the session owns the project but makes no sound; `Mixer::process` in `crates/ff-dsp` is only called
by the offline render. This story runs the same `Mixer` inside a cpal output stream and adds the transport.

Files touched: new `crates/ff-engine/src/{audio.rs, transport.rs, live.rs}`, `crates/ff-engine/src/session.rs`,
`crates/ff-dsp/src/{mixer.rs, graph.rs}` (parameter smoothing, swapping compiled patches),
`crates/ff-core/src/registry.rs`, `crates/ff-cli/src/route.rs`, `Cargo.toml`, `Cargo.lock`, `deny.toml`,
`.github/workflows/ci.yml`, `README.md`.

External packages (slopcheck): cpal 0.18.2 [OK] with `features = ["pipewire"]`, rtrb 0.4.1 [OK].
Build needs `libpipewire-0.3` development files and clang (present here: 1.6.12 and 23.1.5), and the `alsa-lib`
development files: cpal depends on `alsa` on Linux whichever host is used (`alsa-sys` ← `alsa` ← `cpal` in the
planning probe's dependency tree).

Verified details (cpal 0.18.2 docs, README and changelog):
- 0.18.0: "PipeWire: New host for Linux and BSD via the native PipeWire API" and "Default host priority:
  PipeWire > PulseAudio > ALSA", so `cpal::default_host()` is PipeWire when the feature is on and the server runs.
- `device.build_output_stream(config, move |data: &mut [f32], _: &cpal::OutputCallbackInfo| { … }, move |err| { … }, None)`.
- "Streams are always returned in a paused state, so we must call `Stream::play`". (`start` exists only on the
  unreleased 0.19; pin `cpal = "0.18"`.)
- Buffer size is requested with `config.buffer_size = cpal::BufferSize::Fixed(n)`.
- This machine: PipeWire clock rate 48 000 Hz, quantum 1024 by default (32 to 2048 allowed), and the user's
  `ulimit -r` is 0, so real-time priority can only come from PipeWire's own data thread or rtkit.

## 5. Requirements

#### ADDED: Live engine (`ff-engine/src/live.rs`)

- `LiveEngine::process(&mut self, out: &mut [f32])` is the whole audio callback: drain messages from an
  `rtrb::Consumer`, advance the transport, call `Mixer::process`. cpal only calls it.
- It never allocates, frees, locks or does IO. Data it replaces (old compiled patches, old note lists) goes back
  to the session thread through a second ring and is dropped there.
- The session thread turns each executed command into the smallest message: a value change (`block set`, track
  volume, mute, tempo, loop) is a message of a few numbers; a note edit swaps that track's note list; a structural
  patch edit swaps that track's compiled patch.
- Value changes ramp over 10 ms. Sounding notes keep sounding through value changes and note edits.
- Reason for depth: `LiveEngine` is separate from the cpal glue so the callback can be tested offline, sample by
  sample, with no sound card.

#### ADDED: Transport

- Session commands `play`, `stop`, `seek <beat>`. `play` starts from the current position. `stop` releases the
  sounding notes and keeps the position; `stop` while stopped moves to the loop start when the loop is on, else to
  beat 0.
- With the loop on, the position wraps from loop end to loop start on the exact sample; notes still held at the
  wrap are released, and notes at the loop start sound again.
- `tempo set` while playing keeps the position in beats.
- A note added ahead of the playhead sounds when the playhead reaches it; a sounding note that is removed is
  released.
- The position is published by the audio thread through an atomic and read by `status`.

#### ADDED: Audio output (`ff-engine/src/audio.rs`)

- Open `cpal::default_host()`, its default output device, stereo `f32` at the device's rate (48 000 Hz here),
  buffer `Fixed(256)` by default. `ff serve --buffer N` accepts 64 to 2048. When the fixed size is refused the
  stream opens with the default buffer.
- The mixer runs at the stream's sample rate, whatever it is.
- When there is no PipeWire host, the next host is tried and `status` says which. When no device opens, or with
  `ff serve --no-audio`, a clock thread calls `process` at real-time pace into a scratch buffer, so the transport
  and every command still work without sound.
- The stream error callback counts errors; it does not print from the audio thread.
- `status --json` gains `"transport": {"playing","position","tempo","loop"}` and
  `"audio": {"host","device","rate","buffer","errors"}` (`"audio": null` with `"audio_reason"` when silent).

#### MODIFIED: CI packages and dependency rules (`.github/workflows/ci.yml`, `deny.toml`)

**Before:** (e01s01) the `test` job installs no system packages, and `deny.toml` has no `skip` entry, because no
crate links a system library and no crate appears in two versions.

**After:** the `test` job installs `libpipewire-0.3-dev`, `libclang-dev` and `libasound2-dev` with
`sudo apt-get install --no-install-recommends` (after `sudo apt-get update`) before it compiles, and `README.md` lists the same three as build
requirements with their Arch names (`pipewire`, `clang`, `alsa-lib`). `deny.toml` gains one `skip` entry, with a
`reason` naming the crate that brings it, for each duplicate version `cargo deny check bans` reports on this
story's lockfile. The planning probe saw four with cpal and midir together: `bitflags` 1.3.2 (from `ebur128`,
beside 2.x), and `nom` 7.1.3, `shlex` 1.3.0 and `syn` 2.0.119 (build dependencies of `bindgen` under
`pipewire-sys` and `libspa-sys`). No `skip-tree`, no lowering of `multiple-versions`, and no licence is added to
the allow list.

- Every test of this story passes with no sound card and no PipeWire server, as CI has neither: the session tests
  use `--no-audio`, and `device_smoke` is `#[ignore]`.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked offline by driving `LiveEngine::process` directly:

- Play, then 48 000 frames at 120 bpm: the position is 2.0 beats. After `tempo set 60` and 48 000 more frames:
  3.0 beats.
- With a loop from 0 to 4 and a note at beat 0, the note onset appears in the output every 4 beats, on the same
  sample offset each time.
- The output of play-from-zero equals the offline render of the same project, sample for sample, for the first
  ten seconds.
- `block set` on a filter cutoff during a held note changes the spectrum within 20 ms and produces no sample
  step larger than the same note makes without the change.
- A note added two beats ahead while playing sounds on time; `stop` brings the output to silence within the
  patch's release time.
- After warm-up, 10 000 calls of `process` with messages arriving in between make zero allocations and zero
  frees (counted with a test-only global allocator).

Checked through the binary with `ff serve --no-audio`:

- `ff play` then `ff status --json` shows `playing` true and a position that grows; `ff stop` freezes it;
  a second `ff stop` returns it to 0; `ff seek 8` sets it to 8.
- `ff commands --json` lists `play`, `stop` and `seek` as session commands.

Checked by hand on this machine (PipeWire running, Steinberg UR28M as output):

- `ff serve song.ffp` then `ff play` is audible, `ff status` names the PipeWire host and a 256-frame buffer, and
  `pw-top` shows the stream with no growing error count over one minute of playback.
- `ps -Lo comm,cls,rtprio -p "$(pgrep -x ff)"` shows the audio thread's scheduling class. When it is not
  real-time, enable cpal's `realtime-dbus` feature and check again; record the outcome in `README.md`.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff="$PWD/target/debug/ff"
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp/run"
mkdir -p "$XDG_RUNTIME_DIR"
"$ff" serve --no-audio > "$tmp/serve.log" &
until grep -q '^listening' "$tmp/serve.log"; do sleep 0.1; done
"$ff" track add lead
"$ff" note add t1 C4 0 1
"$ff" loop set 0 4
"$ff" loop on
"$ff" play
sleep 1
"$ff" status --json | jq -e '.transport.playing == true and .transport.position > 0'
"$ff" stop
"$ff" seek 8
"$ff" status --json | jq -e '.transport.playing == false and .transport.position == 8'
"$ff" quit --force
wait
rm -rf "$tmp"
# With sound, on a machine with PipeWire: opens the default output for half a second.
cargo test -p ff-engine --locked --test device_smoke -- --ignored
```
