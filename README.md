# Fast Forward

Fast Forward is a digital audio workstation for people and AI agents, written in Rust.
The goal is for people to play and edit in a window while agents work on the same project through `ff`.
For now, `ff` only prints help and version information.

## Setup

On Linux x86_64, install [rustup](https://rustup.rs/) and [mise](https://mise.jdx.dev/), then run:

```bash
rustup toolchain install
mise install
```

Rustup reads `rust-toolchain.toml`. Mise reads `mise.toml` and `mise.lock`.
If you do not use mise, install the four versions listed in `mise.toml` and put them on your `PATH`.

## Verification

Run `bash tools/check.sh` before pushing. CI runs the same gate.
If the mise tools aren't on your `PATH`, run `mise exec -- bash tools/check.sh`.
Use `bash tools/check.sh clippy test` to run just those two steps.

This repository has no licence yet.
