# e01s02 — Notes in, WAV out

## 1. Story

As an agent with a shell, I add notes to a project file with `ff` and render it to a WAV file, with no window and
no sound card, so that the thinnest path from a command to audible sound exists before anything else.

## 2. Type, risk, context

- Type: feature (walking skeleton, greenfield). Risk: P0. BCPs: 8.
- Depends on: e01s01 (the workspace, the lints, `tools/check.sh` and CI exist; `ff` prints only help and version).
- Shared reference: `specs/epics/e01-fast-forward-v1/architecture.md`.

Accepted limits: one fixed built-in sound (a saw oscillator through an ADSR envelope) until e01s04 makes patches
data; only `project new`, `track add`, `note add`, `tempo set`, `state` and `render` exist; no undo yet; headless
only (`-p FILE` is required); the WAV is always 48 000 Hz stereo 32-bit float.

## 3. Context

e01s01 left a workspace with one crate, `crates/ff-cli`, whose `ff` prints help and version. This story adds the
first vertical slice through three crates:

- new `crates/ff-core`: `Project`, `Track`, `Note`, time and pitch types, `Command`, `Document`, JSON load and
  save.
- new `crates/ff-dsp`: `Osc`, `Env`, a fixed voice, a 16-voice track, `Mixer`, `render()`.
- `crates/ff-cli`: the commands below, and `crates/ff-cli/src/output.rs`, the only module that writes to stdout
  and stderr.
- `Cargo.toml` (new entries in `[workspace.dependencies]`), `Cargo.lock`, `tools/check.sh` (doctests),
  `crates/ff-cli/tests/snapshots/cli__help.snap` (the help now lists commands), `README.md`.

`ff-engine` and `ff-ui` are not created yet.

Rules from e01s01 that shape this code (architecture.md §6): each new crate has `[lints] workspace = true` and
starts `src/lib.rs` with `#![forbid(unsafe_code)]`; every public item has a doc comment; no `unwrap`, `panic!`,
`println!` or `std::process::exit` outside tests, so `ff-cli` prints through `std::io::Write` in `output.rs` and
`main` returns `ExitCode`; a dependency is added to `[workspace.dependencies]` as `major.minor` by the task that
first uses it, because the gate rejects an unused one.

External packages (slopcheck): serde 1.0.229 [OK], serde_json 1.0.154 [OK], thiserror 2.0.21 [OK], clap 4.6.10
[OK], hound 3.5.1 [OK], anyhow 1.0.105 [OK], tempfile 3.27.0 [OK], insta 1.49.0 [OK]; insta-cmd 0.7.0 is already
in the workspace.

Tests: end-to-end tests run the real binary with `std::process::Command::new(env!("CARGO_BIN_EXE_ff"))`. What `ff`
prints is checked with `insta_cmd::assert_cmd_snapshot!`; each test runs with a temporary directory as its working
directory and passes relative file names, so no snapshot holds a machine path. Snapshots hold text and rounded
numbers, never audio bytes or a hash of them.

Verified detail: hound writes with `hound::WavWriter::create(path, hound::WavSpec { channels, sample_rate,
bits_per_sample, sample_format })` and `hound::SampleFormat::Float` for 32-bit float.

## 5. Requirements

#### ADDED: Project model (`ff-core`)

- `Project { name, tempo, loop, tracks, next_id }`, `Track { id, name, volume_db, muted, notes }`,
  `Note { id, pitch, start, length, vel }`. All fields private, read through accessors.
- Time is `Ticks(i64)`, 960 per beat. It serializes as beats (`0.5`), and parsing rounds to the nearest tick.
- Pitch parses `C4` (= 60), `F#3`, `Bb2` and `0`–`127`; it serializes as the MIDI number.
- Ids: `t1`, `t2`, … and `n1`, `n2`, … from `next_id` counters stored in the file; an id is never reused.
- Defaults for a new project: tempo 120, loop off from 0 to 16, no tracks.

#### ADDED: Commands and document (`ff-core`)

- `enum Command { TrackAdd, NoteAdd, TempoSet }` with serde wire form `{"cmd":"note add","args":{…}}`.
- `Document::execute(cmd) -> Result<Outcome, CommandError>` validates, applies and bumps `revision`.
  `Outcome` names what was created (`{"track":"t1"}`, `{"note":"n3"}`).
- Validation: tempo 20–400; track must exist; pitch 0–127; `start >= 0`; `length > 0`; velocity 1–127.
- `CommandError` carries `code`, `message` and `hint`. The message names what exists, for example
  `track "t9" does not exist. Tracks: t1 (lead).`
- Reason for depth: `Document` is the single door for changes so that undo, the registry, the socket and the UI
  arriving in later stories all wrap one function.

#### ADDED: Project file (`ff-core`)

- `<name>.ffp`: pretty JSON with `"format": "fast-forward"`, `"format_version": 1`, then the project.
- Notes are written sorted by start, then pitch, then id; tracks in creation order.
- Saving writes a temporary file in the same directory and renames it over the target.
- Loading a file with another `format` or a newer `format_version` fails with a clear message.
- Load then save of an unchanged project produces identical bytes.

#### ADDED: Fixed voice and offline render (`ff-dsp`)

- `Osc` (band-limited saw, PolyBLEP) and `Env` (ADSR: 5 ms, 100 ms, 0.7, 150 ms) as separate structs, wired in
  code into one voice. Velocity scales level. Each voice is −12 dB so chords do not clip.
- 16 voices per track; when all are busy the oldest is taken.
- `Mixer::process(&mut self, out: &mut [f32])` fills interleaved stereo and is the only place sound is made. It
  does not allocate. Track `volume_db` and `muted` are applied here.
- `render(&Project, tail: Option<f64>) -> Vec<f32>` at 48 000 Hz, from beat 0. Without a tail it runs until every
  voice has finished after the last note (capped at 30 s); with `--tail S` it runs to the end of the last note
  plus exactly S seconds. An empty project renders 0.1 s of silence.
- Two renders of the same project are bit-identical.

#### ADDED: `ff` binary (`ff-cli`)

- `ff project new <file>` creates a project; it refuses to overwrite an existing file.
- `ff -p <file> track add [name]`, `ff -p <file> note add <track> <pitch> <start> <length> [--vel N]`,
  `ff -p <file> tempo set <bpm>`: load, execute, save.
- `ff -p <file> state [--json]`: text is a short summary (name, tempo, each track with its note count); JSON is
  the project file content plus `"revision"`.
- `ff -p <file> render <out.wav> [--tail S]` writes the WAV and prints its path, duration and peak.
- `--json` on any command prints the `Outcome` as JSON. Exit 0 on success, 1 on failure, errors on stderr.
- Without `-p`: `error: no project. Pass -p FILE.` (the running app arrives in e01s07).

#### MODIFIED: The gate's `test` step (`tools/check.sh`)

**Before:** (e01s01) the `test` step runs `cargo nextest run --workspace --all-features --locked`. Doctests are not
run, because the workspace has no library crate and `cargo test --doc` fails without one.

**After:** the `test` step runs the same nextest command and then `cargo test --doc --workspace --locked`, since
nextest does not run doctests and `ff-core` and `ff-dsp` are libraries. Each of the two crates has one doctest on
its main entry point (`Document::execute`, `render`), so the step has something to run.

## 17. Acceptance

- Given no file, when `ff project new song.ffp` runs, then `song.ffp` exists, is valid JSON and has
  `format_version` 1.
- Given a new project, when a track and the notes C4, E4, G4 are added, then `ff -p song.ffp state --json` lists
  one track `t1` with three notes `n1`–`n3` whose `start` and `length` are in beats.
- Given that project, when `ff -p song.ffp render out.wav` runs, then `out.wav` is 48 000 Hz stereo float, ends
  within 0.5 s after the last note ends, is not silent and its peak is below 1.0. With `--tail 1` it lasts exactly
  the notes' length plus one second.
- Given the same project rendered twice, then both WAV files are byte-identical.
- Given a 440 Hz note (A4) alone, then the strongest frequency in the render is within 1 % of 440 Hz.
- Given `ff -p song.ffp note add t9 C4 0 1`, then the exit code is 1, stderr names the tracks that exist, and
  `song.ffp` is unchanged.
- Given `ff -p song.ffp note add t1 H9 0 1`, then the error explains the accepted pitch forms.
- `bash tools/check.sh` passes, with the doctests of `ff-core` and `ff-dsp` running in its `test` step, and the
  pull request's `ci` check is green.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
tmp=$(mktemp -d)
"$ff" project new "$tmp/song.ffp"
"$ff" -p "$tmp/song.ffp" track add lead
"$ff" -p "$tmp/song.ffp" tempo set 100
"$ff" -p "$tmp/song.ffp" note add t1 C4 0 1
"$ff" -p "$tmp/song.ffp" note add t1 E4 1 1 --vel 90
"$ff" -p "$tmp/song.ffp" note add t1 G4 2 2
"$ff" -p "$tmp/song.ffp" state --json | jq -e '.tracks[0].notes | length == 3'
"$ff" -p "$tmp/song.ffp" render "$tmp/out.wav"
ffprobe -v error -show_entries stream=sample_rate,channels -of csv=p=0 "$tmp/out.wav" | grep -qx '48000,2'
! "$ff" -p "$tmp/song.ffp" note add t9 C4 0 1
rm -rf "$tmp"
```
