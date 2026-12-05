# e01s09 — Play and record from the MIDI keyboard

## 1. Story

As a person at the keyboard, I press keys and hear the armed track's patch, and `ff record` writes what I play
into that track as notes, one undo step per take, so that I can play ideas in and the agent can work on them.
A metronome keeps time while I record.

## 2. Type, risk, context

- Type: feature with an external integration (ALSA sequencer through midir). Risk: P0. BCPs: 8.
- Depends on: e01s08.
- Shared reference: `specs/epics/e01-fast-forward-v1/architecture.md` §2, §3 (MIDI input) and §5.

Accepted limits: note on and note off only (no sustain pedal, pitch bend, aftertouch or other controllers); all
MIDI channels are merged; no quantize and no count-in; recorded timing is exact to one audio buffer (5.3 ms at
256 frames and 48 000 Hz); a keyboard plugged in after start needs `ff midi rescan`; one armed track at a time;
recorded notes appear in the project when the take or the loop pass ends, not while a key is held; the click
is fixed to 4/4 and is never part of a render.

## 3. Context

After e01s08 the app plays the project, but the only source of notes is the project itself. This story connects
MIDI inputs, plays incoming notes on the armed track, and adds the recorder and the metronome.

Playing a key is not a project edit, so live notes go from the MIDI thread straight to the audio thread. What the
recorder keeps is a project edit, and it enters the project the way everything else does: the session thread
executes a batch of `note add` commands.

Files touched: new `crates/ff-engine/src/{midi.rs, recorder.rs, click.rs}`, `crates/ff-engine/src/{live.rs,
session.rs, transport.rs}`, `crates/ff-core/src/registry.rs` (session command specs), `crates/ff-cli/src/route.rs`,
`Cargo.toml`, `Cargo.lock`, `deny.toml`, `AGENTS.md`, `README.md`.

External packages (slopcheck): midir 0.11.2 [OK]. Build needs the `alsa-lib` development files (present here:
1.2.16.1), which CI already installs since e01s08 (`libasound2-dev`).

Verified details (midir 0.11.2 docs and README):
- `MidiInput::new(client_name)`, `ports()`, `port_name(&port)`, `connect(&port, port_name, callback, data)`.
  `connect` takes the `MidiInput` by value, so the app makes one `MidiInput` per connected port. The connection
  lives while the returned `MidiInputConnection` is kept.
- Callback: the "first parameter … is a timestamp (in microseconds)" and "the second parameter contains the actual
  bytes of the MIDI message".
- "midir can't tell your app when a port is added, removed or renamed".
- `create_virtual` (Unix) opens a virtual input port, used by the device test.
- This machine: the keyboard arrives on the UR28M's MIDI input, ALSA port `Steinberg UR28M MIDI 1`.

## 5. Requirements

#### ADDED: MIDI input (`ff-engine/src/midi.rs`)

- `parse(bytes: &[u8]) -> Option<MidiNote>` keeps note on (`0x9n`, velocity above 0) and note off (`0x8n`, or
  `0x9n` with velocity 0) and drops everything else, including short or malformed messages.
- `MidiRouter::handle(&mut self, bytes: &[u8])` is the whole midir callback: parse, push into an
  `rtrb::Producer`. It never allocates, locks or does IO. When the ring is full the event is dropped and counted.
- At start the app connects every input port except those whose name contains `Midi Through` and its own.
  `ff serve --no-midi` and `ff open --no-midi` connect none.
- `ff midi list` prints each input port and whether it is connected. `ff midi connect <port>` takes a
  case-insensitive part of the name; no match or more than one match is an error that lists the ports.
  `ff midi rescan` connects new ports and drops ports that are gone.
- When a port disappears, every note it was holding is released.
- Reason for depth: `MidiRouter::handle` takes bytes, not a midir type, so every test below runs without a MIDI
  device.

#### ADDED: Live notes (`ff-engine/src/live.rs`)

- `ff track arm <t>` (session command) picks the track the keyboard plays. With no explicit choice the first
  track is armed. Removing the armed track arms the first remaining track. The armed track is session state and
  is not saved in the project file.
- The audio thread reads MIDI events at the start of each block and plays them on the armed track's patch, with
  the transport stopped or running. A muted track stays silent.
- A key held while the armed track changes is released on the old track.
- With no tracks, incoming notes are ignored.

#### ADDED: Recorder (`ff-engine/src/recorder.rs`)

- `ff record` (session command): starts playback with recording on, or turns recording on when already playing.
  `ff record` while recording ends the take and keeps playing. `ff stop` ends the take and stops.
  With no tracks it fails: `there is no track to record on. Add one with ff track add.`
- The audio thread stamps each event with the transport position of its block, minus one output buffer (the
  player hears the project one buffer late), never below 0, and sends it to the session thread over a ring.
- When a take ends, the session thread executes one batch of `note add` on the armed track: one undo step.
  A take with no notes executes nothing and leaves the revision unchanged.
- Pitch and velocity are kept as played. A key still held when the take ends becomes a note ending at that
  position. A note is never shorter than the model's shortest length.
- Loop recording: when the position wraps, the finished pass is committed as its own undo step, so it plays back
  on the next pass. A key held across the wrap ends at the loop end.
- Changing the armed track while recording ends the take first.

#### ADDED: Metronome (`ff-engine/src/click.rs`)

- `ff click on|off` (session command, session state, off at start).
- While the transport runs, a 20 ms sine click starts on the exact sample of every beat: 1500 Hz on the first
  beat of each four, 1000 Hz on the others, at −12 dBFS. It is mixed after the tracks, in `LiveEngine` only.
- `Mixer::process` does not know the click, so `ff render` and `ff measure` never contain it.

#### ADDED: Status

- `status --json` gains `"armed"` (track id or null), `"recording"`, `"click"` and
  `"midi": {"ports": [{"name","connected"}], "dropped": N}` (`"midi": null` with `--no-midi`).
- `ff commands --json` lists `record`, `click on`, `click off`, `track arm`, `midi connect` and `midi rescan` as
  session commands and `midi list` as a query.

#### MODIFIED: Dependency rules (`deny.toml`)

**Before:** (e01s08) `deny.toml` skips the duplicate versions that cpal's tree brought.

**After:** when `cargo deny check bans` reports a further duplicate on this story's lockfile, `deny.toml` gains a
`skip` entry for it with a `reason`. The planning probe saw none beyond the four listed in e01s08, so the likely
change is none. CI needs no new package.

- Every test of this story passes with no MIDI device and no ALSA sequencer: the session tests use `--no-midi`
  and feed bytes to `MidiRouter::handle` directly, and `midi_device` is `#[ignore]`.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked offline by calling `MidiRouter::handle` and `LiveEngine::process` directly (48 000 Hz, 256 frames,
120 bpm):

- `[0x90, 60, 90]` with the transport stopped makes the armed track sound within the next block;
  `[0x80, 60, 0]` and `[0x90, 60, 0]` both release it.
- `[0xB0, 64, 127]`, `[0xE0, 0, 64]`, `[0x90, 60]` and an empty slice change nothing.
- Recording from beat 0, a key pressed at frame 24 000 and released at frame 48 000 becomes one note on the armed
  track: pitch C4, velocity 90, start within 0.02 beat of 1.0, length within 0.02 beat of 1.0.
- One `undo` removes every note of a take of three notes; `redo` brings them back.
- A key held at `stop` becomes a note that ends at the stop position.
- A take with no keys pressed leaves the revision and the undo depth unchanged.
- With a loop from 0 to 4, a note played in the first pass is in the project and sounds during the second pass;
  a note played in the second pass is added too; there are two undo steps.
- A key held across the loop end becomes a note that ends at beat 4.
- `track arm t2` moves the keyboard to `t2`; a key held during the change is released on `t1`.
- With the click on, a click starts every 24 000 frames, and every fourth one is the 1500 Hz click. The offline
  render of the same project is the same bytes with the click on or off.
- The zero-allocation test of e01s08 still passes with MIDI events and the click in the traffic.

Checked through the binary with `ff serve --no-audio --no-midi`:

- `ff midi list --json` prints `[]` and `ff status --json` has `"midi": null`.
- `ff record` on an empty project exits 1 with the message above.
- `ff track arm t2`, `ff click on` and `ff record` show in `ff status --json` as `"armed": "t2"`, `"click": true`,
  `"recording": true`; `ff stop` sets `recording` to false.

Checked by hand on this machine (UR28M, keyboard on its MIDI input):

- `ff midi list` shows `Steinberg UR28M MIDI 1` as connected.
- Keys sound on the armed track with no audible delay; `ff record`, eight bars with the click, `ff stop`:
  `ff note list t1` shows the phrase in time, and `ff undo` removes it.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff="$PWD/target/debug/ff"
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp/run"
mkdir -p "$XDG_RUNTIME_DIR"
"$ff" serve --no-audio --no-midi > "$tmp/serve.log" &
until grep -q '^listening' "$tmp/serve.log"; do sleep 0.1; done
! "$ff" record
"$ff" track add lead
"$ff" track add bass
"$ff" track arm t2
"$ff" click on
"$ff" record
"$ff" status --json | jq -e '.armed == "t2" and .click == true and .recording == true and .midi == null'
"$ff" stop
"$ff" status --json | jq -e '.recording == false and .undo_depth == 2'
"$ff" midi list --json | jq -e '. == []'
"$ff" quit --force
wait
rm -rf "$tmp"
# With the ALSA sequencer present: sends notes through a virtual port.
cargo test -p ff-engine --locked --test midi_device -- --ignored
```
