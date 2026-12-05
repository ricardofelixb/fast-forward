# Fast Forward

Fast Forward is a digital audio workstation for people and AI agents, written in Rust.
The goal is for people to play and edit in a window while agents work on the same project through `ff`.
`ff` runs headless. It can edit tracks, notes, tempo, and loops, and render a WAV without a display or sound card.

## Setup

On Linux x86_64, install [rustup](https://rustup.rs/) and [mise](https://mise.jdx.dev/), then run:

```bash
rustup toolchain install
mise install
```

Rustup reads `rust-toolchain.toml`. Mise reads `mise.toml` and `mise.lock`.
If you do not use mise, install the four versions listed in `mise.toml` and put them on your `PATH`.

## Render a chord

```bash
cargo run --locked -p ff-cli -- project new song.ffp
ff=./target/debug/ff
"$ff" -p song.ffp track add lead
"$ff" -p song.ffp tempo set 100
"$ff" -p song.ffp note add t1 C4 0 1
"$ff" -p song.ffp note add t1 E4 0 1 --vel 90
"$ff" -p song.ffp note add t1 G4 0 1
"$ff" -p song.ffp state --json
"$ff" -p song.ffp render out.wav
```

Note times are in beats. Pitches can be note names such as `C4` and `Bb2`, or MIDI numbers from 0 to 127.
The built-in saw synth renders 48 kHz stereo float WAV. `render out.wav --tail 1` keeps exactly one second
after the last note instead of stopping when the envelope finishes.

## Edit a live project

Start `ff serve song.ffp` in one terminal, or use `ff serve` to start with an empty project.
The server prints `listening` when it is ready. In another terminal, leave off `-p`:

```bash
ff track add lead
ff note add t1 C4 0 1
ff undo
ff redo
ff status --json
ff save song.ffp
ff quit
```

`ff save` reuses the current file if there is one. `ff open FILE --discard` and `ff quit --force`
throw away unsaved changes; without those flags, the commands refuse to do so. Ctrl+C in the serving
terminal also discards unsaved changes. The last 500 undo steps are kept in memory and lost on exit.
The session has no window or audio playback yet. `ff measure` and `ff render out.wav` still work.

## Command cheat sheet

`ff commands` lists the commands and `ff commands --json` adds types, ranges, defaults, and examples.
Use `ff note --help` for the group or `ff note set --help` for a single command.

Omit `-p` to work live, or add `-p song.ffp` before the command to work on disk. You can read the
saved copy of the live project with `-p`, but cannot edit it that way. In `ff commands --json`,
`needs_app` marks commands that only work live.

| Command | What it does |
| --- | --- |
| `state --json` | Read the whole project. |
| `track list --json`, `note list t1 --from 0 --to 4 --json` | List tracks or notes. Note ranges include the start and exclude the end. |
| `track add lead`, `track rename t1 bass`, `track remove t1` | Create, rename, or remove a track. |
| `track volume t1 -6`, `track mute t1` | Set gain in dB and toggle mute. Pass `on` or `off` to set mute explicitly. |
| `note add t1 C4 0 1 --vel 90`, `note set n1 --length 0.5` | Add or change a note. Note IDs are unique across tracks. |
| `note remove n1 n2`, `note clear t1 --from 0 --to 4` | Remove notes by ID or by starting beat. |
| `tempo set 100`, `loop set 0 4`, `loop on`, `loop off` | Change tempo or loop settings. |

`batch` applies all edits or none. It saves once in headless mode:

```bash
ff -p song.ffp batch <<'JSONL'
{"cmd":"note add","args":{"track":"t1","pitch":"C4","start":0,"length":1}}
{"cmd":"note add","args":{"track":"t1","pitch":"E4","start":1,"length":1}}
JSONL
```

Use `ff batch` without `-p` for one live undo step. Separate headless invocations do not share undo history.

## Verification

Run `bash tools/check.sh` before pushing. CI runs the same gate.
If the mise tools aren't on your `PATH`, run `mise exec -- bash tools/check.sh`.
Use `bash tools/check.sh clippy test` to run just those two steps.

This repository has no licence yet.
