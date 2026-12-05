# e01s01 — Strict verification from the first pull request

## 1. Story

As the person who merges, I want every pull request checked by one strict gate that runs the same way on my
machine, in an agent's shell and in CI, so that code written by agents arrives formatted, lint-clean, tested and
with known dependencies before any feature exists.

## 2. Type, risk, context

- Type: infrastructure (step 0, greenfield). Risk: P0. BCPs: 5.
- Depends on: nothing in this epic. The conductor has already created the public repository
  `ricardofelixb/fast-forward` and pushed a bootstrap commit to `main` that holds only this capsule.
- Shared reference: `specs/epics/e01-fast-forward-v1/architecture.md` §6 (every pick with its reason, and what was
  rejected) and `specs/epics/e01-fast-forward-v1/verification-files.md` (the verified content of every file).

Accepted limits: `ff` only prints its help and version; there is no library crate yet, so doctests join the gate in
e01s02; Linux x86_64 only; no licence file and no `license` field (the choice is still open); the check tools come
from mise, and a machine without mise installs the four pinned versions by hand; dependency and tool updates are
made by hand; binaries are not bit-identical across machines.

## 3. Context

The repository holds only `specs/`. This story adds everything later stories are checked by, plus the smallest
real crate, so that every check has something to check:

- `rust-toolchain.toml`, `mise.toml`, `mise.lock`, `Cargo.toml`, `Cargo.lock`, `rustfmt.toml`, `clippy.toml`,
  `deny.toml`, `typos.toml`, `.config/nextest.toml`, `.cargo/config.toml`, `.gitignore`.
- `tools/check.sh`: the gate.
- `.github/workflows/ci.yml`: CI.
- `crates/ff-cli`: the `ff` binary with `--help` and `--version`, and two snapshot tests.
- `AGENTS.md` and `README.md`.

`ff-core`, `ff-dsp`, `ff-engine` and `ff-ui` are not created yet.

Start from `verification-files.md`. It has the content of each file above, as run on a scratch workspace while
planning. Change a value only with a reason written in the pull request.

External packages (slopcheck): clap 4.6.10 [OK], insta-cmd 0.7.0 [OK] (it brings insta 1.49.0).
Check tools, as prebuilt binaries through mise: typos 1.53.0, cargo-deny 0.22.3, cargo-nextest 0.9.152,
cargo-shear 1.14.1. Actions: `actions/checkout` v7.0.1, `Swatinem/rust-cache` v2.9.3, `jdx/mise-action` v5.5.0.

Verified details:

- `rustup toolchain install` with no argument installs the toolchain named in `rust-toolchain.toml`, with its
  profile and components (rustup 1.29.3, on this machine and on the `ubuntu-26.04` runner).
- `mise install` reads `mise.toml` and `mise.lock` and installs the four tools in about 3 s. cargo-shear is not in
  the mise registry, so its entry uses the `github:` backend.
- `[workspace.lints.cargo]` and `registry.global-min-publish-age` are stable from Cargo 1.100, and
  `CARGO_BUILD_WARNINGS=deny` from Cargo 1.97.
- Clippy's `allow-unwrap-in-tests` covers `#[test]` functions only. A helper function in `tests/*.rs` that unwraps
  fails with ``used `unwrap()` on a `Result` value``; helpers use `expect("why")` or return `Result`.
- cargo-shear reports `insta` as unused when a crate only calls `insta_cmd::assert_cmd_snapshot!`, so this story
  depends on `insta-cmd` alone. A later story adds `insta` when it calls it directly.
- insta never writes a snapshot when `INSTA_UPDATE=no`. The first snapshots are written once with
  `INSTA_UPDATE=always cargo nextest run --workspace --locked`.
- Planted faults must be built in their own target directory. A test binary built from a copy of the repository
  and left in the real `target/` made the next real run fail.
- The gate is in `tools/`, not `scripts/`: the Bigpowers runner keeps its own untracked `scripts` link in the
  working tree.

## 5. Requirements

#### ADDED: Pinned toolchain and tools

- `rust-toolchain.toml` pins Rust 1.100.1 with the `minimal` profile plus `clippy` and `rustfmt`. No other file
  names a compiler version except `rust-version = "1.100"` in `Cargo.toml`.
- `mise.toml` pins the four check tools by exact version and `mise.lock` pins each download by checksum.
- `Cargo.lock` is committed. Every cargo command in the gate passes `--locked`.
- `.cargo/config.toml` sets `global-min-publish-age = "3 days"`.

#### ADDED: Workspace and lints

- A workspace at the root with `members = ["crates/*"]`, `resolver = "3"`, edition 2024, `publish = false`.
  Every dependency version is declared once, in `[workspace.dependencies]`, as `major.minor`.
- `[workspace.lints]` holds the rust, rustdoc, cargo and clippy tables from `verification-files.md`. Every crate
  has `[lints] workspace = true`; Cargo's `missing_lints_inheritance` fails one that does not.
- Lints are `warn` in the manifest and errors in the gate.
- A lint is silenced only with `#[expect(lint, reason = "…")]` on the smallest item. `#[allow]` fails the gate.
- Every `src/lib.rs` and `src/main.rs` has the line `#![forbid(unsafe_code)]`.
- A module with children is `name.rs` beside `name/`, never `name/mod.rs`.

#### ADDED: The gate, `tools/check.sh`

- `bash tools/check.sh` runs every step in this order and stops at the first failure:

  | Step | Command | Fails when |
  | --- | --- | --- |
  | `fmt` | `cargo fmt --all --check` | a file is not formatted |
  | `typos` | `typos` | a word in code, docs or specs is misspelt |
  | `unsafe` | a search of every crate root | one lacks `#![forbid(unsafe_code)]` |
  | `deny` | `cargo deny --locked check` | a licence is not on the list, an advisory or a yanked crate is in the tree, a crate appears in two versions, a source is not crates.io |
  | `shear` | `cargo shear --locked --deny-warnings` | a dependency is unused or in the wrong table, or a source file is linked by no module |
  | `clippy` | `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` | any compiler, Cargo or Clippy lint fires, or the lockfile is stale |
  | `test` | `cargo nextest run --workspace --all-features --locked` | a test fails, hangs past 60 s, or no test runs |
  | `doc` | `cargo doc --workspace --no-deps --document-private-items --locked` | a doc comment has a broken link or any rustdoc warning |

- `bash tools/check.sh <step> …` runs only the named steps. An unknown step prints `unknown step: <name>` and
  exits 2.
- The script sets `CARGO_BUILD_WARNINGS=deny`, `INSTA_UPDATE=no` and `RUSTDOCFLAGS="-D warnings"` itself, so the
  result does not depend on the caller's environment.
- On success the last line is `all checks passed: <steps>`.
- A later story that needs a new check adds a step here. It never adds a command to the workflow.

#### ADDED: CI, `.github/workflows/ci.yml`

- Runs on every pull request, on pushes to `main` and every Monday, on `ubuntu-26.04`.
- Job `lint` runs `bash tools/check.sh fmt typos unsafe deny shear`. Job `test` runs
  `bash tools/check.sh clippy test doc`. Job `ci` succeeds only when both did, and is the one check that branch
  protection requires.
- Every `uses:` is pinned to a full commit with the version in a comment.
- `permissions: contents: read`, `persist-credentials: false`, a timeout on every job, and a newer push to a
  pull request cancels the older run.
- The dependency build is cached with `Swatinem/rust-cache` and saved only from `main`. The mise action caches the
  check tools.
- The workflow uses no secret and never calls `cargo` or a check tool directly.

#### ADDED: `ff` binary (`ff-cli`)

- `ff --version` prints `ff 0.1.0`. `ff --help` prints the name `Fast Forward: the AI+Human DAW` and the two
  options.
- `crates/ff-cli/tests/cli.rs` runs the built binary (`env!("CARGO_BIN_EXE_ff")`) and compares exit code, stdout
  and stderr with the committed snapshots `cli__version.snap` and `cli__help.snap`.
- From here on, every story that changes what `ff` prints changes a snapshot in the same pull request.

#### ADDED: `AGENTS.md` and `README.md`

- `AGENTS.md`, under 60 lines, states the working rules: run `bash tools/check.sh` before every push; never
  weaken a lint, a `deny.toml` entry or a snapshot to make a check pass without saying why in the pull request;
  `#[expect]` with a reason, never `#[allow]`; no `unsafe`; no `unwrap()` outside `#[test]` functions, and
  `expect("why this holds")` for an invariant; nothing prints except through `ff-cli`'s output code; output must be
  the same on every run (no clock, no hash-map order, no absolute paths in snapshots); a new dependency goes in
  `[workspace.dependencies]` and must pass `deny`; how to accept a snapshot on purpose; how to bypass the cooldown
  for one crate; one pull request per story.
- `README.md`: what Fast Forward is in three lines, the setup (`rustup` reads the toolchain file, `mise install`
  for the tools), the gate, and that the repository has no licence yet.

## 17. Acceptance

- Given a fresh clone on a machine with rustup and mise, when `mise install` and `bash tools/check.sh` run, then
  the last line is `all checks passed: fmt typos unsafe deny shear clippy test doc` and the exit code is 0.
- Given the tree as committed, when `bash tools/check.sh nope` runs, then it prints `unknown step: nope` and exits
  2.
- Given each of these faults planted alone in a copy of the tree, when the named step runs, then it fails for that
  reason: unformatted code (`fmt`); a misspelt word (`typos`); a crate root without `#![forbid(unsafe_code)]`
  (`unsafe`); `println!`, `unwrap()` outside a test, `#[allow]`, a missing crate doc, an unused dependency and a
  stale lockfile (`clippy`); a snapshot that no longer matches (`test`); a broken doc link (`doc`); a licence
  taken off the allow-list (`deny`); a dev-dependency no test uses (`shear`).
- Given `ff --version`, then stdout is `ff 0.1.0` and the exit code is 0.
- Given the workflow file, then every `uses:` names a 40-character commit, and no step calls `cargo` or a check
  tool directly.
- Given this story's pull request, then the `lint`, `test` and `ci` checks are green on GitHub, and a second run
  of `test` on `main` restores the dependency cache.
- The tree has no `LICENSE` file.

### Verification Script

Run from the repository root. Each `caught` line edits a throwaway copy; if a file differs from
`verification-files.md`, change the edit so that it still plants the fault, never the check.

```bash
set -euo pipefail

# 1. The gate passes on the tree as committed, and rejects a step it does not know.
bash tools/check.sh
if bash tools/check.sh nope >/dev/null 2>&1; then echo "gate accepted an unknown step"; exit 1; fi
test "$(target/debug/ff --version)" = "ff 0.1.0"
test ! -e LICENSE

# 2. The gate fails on each planted fault, for the stated reason. Copies build in their own target directory.
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
export CARGO_TARGET_DIR="$work/target"
main=crates/ff-cli/src/main.rs
caught() { # caught <step> <text the output must hold> <shell edit>
    rm -rf "$work/repo"; mkdir "$work/repo"
    git ls-files -z --cached --others --exclude-standard | xargs -0 cp --parents -t "$work/repo"
    (cd "$work/repo" && bash -c "$3")
    if bash "$work/repo/tools/check.sh" "$1" >"$work/log" 2>&1; then echo "gate missed: $3"; exit 1; fi
    grep -qF -- "$2" "$work/log" || { echo "gate failed for another reason: $3"; cat "$work/log"; exit 1; }
    echo "caught by $1: $2"
}
caught fmt    'Diff in'               "printf 'fn  spare( ){}\n' >> $main"
caught typos  'should be `receive`'   "printf 'We rec%s notes.\n' ieve > NOTES.md"
caught unsafe 'missing #![forbid'     "sed -i '/forbid(unsafe_code)/d' $main"
caught clippy 'print_stdout'          "sed -i 's|ExitCode::SUCCESS|println!(\"x\"); ExitCode::SUCCESS|' $main"
caught clippy 'unwrap_used'           "sed -i 's|ExitCode::SUCCESS|let _n: u8 = \"7\".parse().unwrap(); ExitCode::SUCCESS|' $main"
caught clippy 'allow_attributes'      "printf '#[allow(dead_code)]\nfn spare() {}\n' >> $main"
caught clippy 'missing documentation' "sed -i '1d' $main"
caught clippy 'unused_dependencies'   "sed -i 's|^clap.workspace = true|clap.workspace = true\ninsta-cmd.workspace = true|' crates/ff-cli/Cargo.toml"
caught clippy '--locked'              "sed -i 's|^version = \"0.1.0\"|version = \"0.1.1\"|' Cargo.toml"
caught test   'Snapshot: help'        "sed -i 's|Print help|Print the help|' crates/ff-cli/tests/snapshots/cli__help.snap"
caught doc    'unresolved link'       "sed -i 's|^/// Builds|/// See [\`Missing\`]. Builds|' $main"
caught deny   'license is not explicitly allowed' "sed -i '/\"MIT\",/d; /\"Apache-2.0\",/d' deny.toml"
caught shear  'unused dependency'     "sed -i '/^use insta_cmd/d; /assert_cmd_snapshot/d' crates/ff-cli/tests/cli.rs"

# 3. The workflow runs the gate and nothing else, and pins every action by commit.
grep -q 'bash tools/check.sh' .github/workflows/ci.yml
test -z "$(grep 'uses:' .github/workflows/ci.yml | grep -v -E '@[0-9a-f]{40} # v[0-9]')"
test -z "$(grep -E '^\s+- run: (cargo|typos)' .github/workflows/ci.yml)"
echo "e01s01 verified"
```

## Delivery

The first pull request of the repository, from a branch off the bootstrap commit. After it merges, the conductor
makes the `ci` check required on `main`.
