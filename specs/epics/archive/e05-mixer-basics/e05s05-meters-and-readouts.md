# e05s05 — Live meters and level readouts

## 1. Story

As an agent driving a live session, I run `ff meters --json` while the song plays to see each track's, each
return's and the master's current peak and the limiter's reduction, and `ff measure --return r1 --json` to read
a return's peak and loudness offline, so that I can balance a mix without a window.

## 2. Type, risk, context

- Type: feature. Risk: P1 (adds stores to the audio callback; no new locks or allocations). BCPs: 5.
- Depends on: e05s04.
- Shared reference: `specs/epics/e05-mixer-basics/architecture.md` §3 (meters), §4, §4.2.

Accepted limits: live meters show sample peaks with a 20 dB/s fall, no RMS or LUFS (loudness is read offline
with `ff measure`); projects with more than 256 tracks and returns meter the first 256; `ff meters` reads the
current level, not a peak hold since the last call; `--no-audio` sessions report every level as `null`.

## 3. Context

`ff measure` (`Command::Measure`, `crates/ff-engine/src/query.rs:97`) already reports peak, RMS, integrated LUFS
(through `ebur128`), centroid and clipping for the mix or one track by rendering offline (`Render::range`,
`Render::track_range` in `crates/ff-dsp/src/render.rs`). Live, the callback publishes only the playhead through
atomics (`Playhead` in `crates/ff-engine/src/transport.rs:56`, created in `LiveEngine::new`,
`crates/ff-engine/src/live.rs:111`). This story adds the meter bank of architecture.md §3 beside the playhead and
a `--return` scope to `ff measure`.

Purpose of the meter bank and who reads it: the window's mixer (e05s06, e05s07) and `ff meters`. Contract:
written only by the audio callback with plain atomic stores once per buffer, read by any thread at any time,
each slot self-describing by its strip key.

Files touched: `crates/ff-dsp/src/{meter.rs (new), lib.rs, returns.rs, master.rs, render.rs}`,
`crates/ff-engine/src/{live.rs, session.rs, audio.rs, query.rs}`, `crates/ff-core/src/registry.rs`,
`crates/ff-cli/src/output.rs`, `README.md`, `AGENTS.md`, CLI snapshots, new tests.

No new external packages.

### Dependents

- `LiveEngine::new` callers (`crates/ff-engine/src/session.rs`, `crates/ff-engine/src/audio.rs`, and the tests
  that build an engine: `crates/ff-engine/tests/{realtime.rs, live_edits.rs, live_mixer.rs, live_returns.rs,
  live_master.rs, click.rs, transport.rs}`) pass the session's `Arc<MeterBank>`; a helper keeps the test call
  sites one line.
- `SessionHandle` (`crates/ff-engine/src/session.rs:458–533`) gains `meters()`, which e05s06 calls each frame.
- `Command::Measure` gains `return`; `Render` gains `return_range`; the `ff measure` text output and snapshots.

## 5. Requirements

#### ADDED: `MeterBank` (`crates/ff-dsp/src/meter.rs`)

- Layout and key encoding as architecture.md §3; `METER_SLOTS = 256`.
- `MeterBank::read(&self) -> MeterReading { strips: Vec<StripLevel { id: String, left: f32, right: f32 }>,
  master: StripLevel, reduction_db: f32 }`, allocating on the reader's thread only, strips in slot order.
- The live `Mixer` keeps a running per-buffer peak for each track strip, each return strip and the master
  (post-limiter), and `Mixer::publish_meters(&mut self, bank: &MeterBank, frames: usize)` stores
  `max(peak, previous × 10^(-20 × frames / rate / 20))` per channel, the master's current reduction, and clears
  the running peaks. `LiveEngine::process` calls it once per buffer after the frame loop.
- On a layout change the slots are rewritten in the new strip order; unused slots get key 0.

#### ADDED: `ff meters` (Session kind, live only)

- `SessionHandle::meters() -> MeterReading`; the session command replies architecture.md §4.2, levels in dBFS
  rounded to 0.1, silent levels `null`, `peak_dbfs` the louder channel.
- Text output: one row per strip, `t1  -14.2 dB  L -14.2  R -15.0`, then `master  -3.1 dB  limiter -0.0 dB`.
- With `-p` it fails with the Session-kind error of `crates/ff-cli/src/route.rs:63`.

#### MODIFIED: `ff measure`

**Before:** `ff measure` measures the mix (`scope: "mix"`) or one track (`--track`, `scope: "t1"`).

**After:** `--return r1` measures the return's strip output fed by every audible track's send, without the
master (`scope: "r1"`); `--track` and `--return` together fail with `cli_error` naming both flags; an unknown
return fails with `unknown_return`.

#### MODIFIED: Documents

**Before:** AGENTS.md "Measuring changes" covers `ff measure` and `--track`.

**After:** it adds `--return r1` and `ff meters --json` for live levels while playing.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-dsp/tests/meters.rs` (new):

- A live `Mixer` playing one track at -6 dB, pan centre: after one buffer the bank shows `t1` with both channels
  equal to the strip's buffer peak and the master equal to the output peak; a hard-left pan shows the right
  channel at 0.
- After the track stops, levels fall by 20 dB per second of frames processed, never rise, and reach 0 below
  -120 dBFS.
- Strip keys decode to `t1`, `t12`, `r3`; after removing a track the slot order follows the new layout and no
  slot names the removed track.
- `ff measure --return`'s render: `Render::return_range` of a return with a `drive` block fed by one send equals
  the return's share of the full render within 1e-6.

Checked by tests in `crates/ff-engine/tests/meters.rs` (new) and `crates/ff-engine/tests/realtime.rs`:

- A session with a playing engine driven by the test clock reports nonzero levels through
  `SessionHandle::meters()` for playing strips and `null` for silent ones; a `--no-audio` session reports all
  `null`.
- The realtime allocation test runs `publish_meters` every buffer, including across a layout change, and counts
  zero allocations and frees in the callback.

Checked through the CLI in `crates/ff-cli/tests/meters.rs` (new), `crates/ff-cli/tests/measure.rs` and the
snapshots:

- `ff meters --json` against `ff serve --no-audio --no-midi` lists every track, return and the master with `null`
  levels; the text form is pinned.
- `ff -p song.ffp meters` fails with the Session-kind error.
- `ff measure --return r1 --json` reports `scope: "r1"`; with `--track t1` too it fails; the snapshots for
  `ff commands` and help are updated and reviewed.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
tmp=$(mktemp -d)
"$ff" project new "$tmp/song.ffp"
"$ff" -p "$tmp/song.ffp" track add lead
"$ff" -p "$tmp/song.ffp" note add t1 C4 0 2
"$ff" -p "$tmp/song.ffp" return add verb --effect reverb
"$ff" -p "$tmp/song.ffp" send set t1 r1 -6
"$ff" -p "$tmp/song.ffp" measure --return r1 --json | jq -e '.scope == "r1" and .silent == false and .lufs != null'
! "$ff" -p "$tmp/song.ffp" measure --return r1 --track t1
! "$ff" -p "$tmp/song.ffp" meters
"$ff" serve --no-audio --no-midi "$tmp/song.ffp" &
server=$!
trap 'kill "$server" 2>/dev/null || true; rm -rf "$tmp"' EXIT
for _ in $(seq 50); do "$ff" status --json >/dev/null 2>&1 && break; sleep 0.1; done
"$ff" meters --json | jq -e '(.strips | map(.id)) == ["t1", "r1"] and .master.peak_dbfs == null'
"$ff" quit --force
wait "$server" || true
```
