# Fast Forward

Fast Forward is a digital audio workstation for people and AI agents, written in Rust.
The goal is for people to play and edit in a window while agents work on the same project through `ff`.
`ff` runs headless. It can create a project, add notes, and render a WAV without a display or sound card.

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
after the last note instead of stopping when the envelope finishes. Run `ff --help` to see the commands.

## Verification

Run `bash tools/check.sh` before pushing. CI runs the same gate.
If the mise tools aren't on your `PATH`, run `mise exec -- bash tools/check.sh`.
Use `bash tools/check.sh clippy test` to run just those two steps.

This repository has no licence yet.
