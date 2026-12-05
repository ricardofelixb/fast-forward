# Fast Forward v1 — verified files for e01s01

The starting content of every file e01s01 creates. Each one was run on a scratch workspace on 2026-12-04 with
Rust 1.100.1, mise 2026.12.2 and the tool versions in `mise.toml`: `bash tools/check.sh` passed, and the
Verification Script of `e01s01-strict-verification.md` caught all thirteen planted faults.
Why each setting was picked is in `architecture.md` §6.

## `rust-toolchain.toml`

```toml
[toolchain]
channel = "1.100.1"
profile = "minimal"
components = ["clippy", "rustfmt"]
```

## `mise.toml`

`mise.lock` is generated beside it with `mise lock --platform linux-x64` and committed. It holds the SHA-256 of each download.

```toml
# Versions of the check tools, for this machine and for CI alike. The compiler is in rust-toolchain.toml.
[tools]
typos = "1.53.0"
cargo-deny = "0.22.3"
cargo-nextest = "0.9.152"
"github:Boshen/cargo-shear" = "1.14.1"
```

## `Cargo.toml`

The feature lists and versions under `[workspace.dependencies]` grow with each story. The lint tables only change in a pull request of their own.

```toml
[workspace]
resolver = "3"
members = ["crates/*"]

[workspace.package]
version = "0.1.0"
edition = "2024"
rust-version = "1.100"
publish = false

[workspace.dependencies]
clap = { version = "4.6", default-features = false, features = ["std", "help", "usage", "error-context"] }
insta-cmd = "0.7"

[workspace.lints.rust]
unsafe_code = "deny"
missing_docs = "warn"
missing_debug_implementations = "warn"
unreachable_pub = "warn"
unused_qualifications = "warn"
unused_lifetimes = "warn"
single_use_lifetimes = "warn"
redundant_lifetimes = "warn"
redundant_imports = "warn"
trivial_casts = "warn"
trivial_numeric_casts = "warn"
let_underscore_drop = "warn"
non_ascii_idents = "warn"
ambiguous_negative_literals = "warn"
unit_bindings = "warn"
rust_2018_idioms = { level = "warn", priority = -1 }

[workspace.lints.rustdoc]
all = { level = "warn", priority = -1 }

[workspace.lints.cargo]
unused_dependencies = "deny"
unused_workspace_dependencies = "deny"
unused_workspace_package_fields = "deny"
missing_lints_inheritance = "deny"

[workspace.lints.clippy]
all = { level = "warn", priority = -1 }
pedantic = { level = "warn", priority = -1 }
nursery = { level = "warn", priority = -1 }
# restriction picks
allow_attributes = "warn"
allow_attributes_without_reason = "warn"
unwrap_used = "warn"
get_unwrap = "warn"
unwrap_in_result = "warn"
panic = "warn"
panic_in_result_fn = "warn"
todo = "warn"
unimplemented = "warn"
dbg_macro = "warn"
print_stdout = "warn"
print_stderr = "warn"
exit = "warn"
mem_forget = "warn"
clone_on_ref_ptr = "warn"
iter_over_hash_type = "warn"
string_slice = "warn"
lossy_float_literal = "warn"
float_cmp_const = "warn"
map_err_ignore = "warn"
error_impl_error = "warn"
filetype_is_file = "warn"
mod_module_files = "warn"
undocumented_unsafe_blocks = "warn"
multiple_unsafe_ops_per_block = "warn"
# allowed with a reason
redundant_pub_crate = "allow"
suboptimal_flops = "allow"
option_if_let_else = "allow"
significant_drop_tightening = "allow"
missing_const_for_fn = "allow"
must_use_candidate = "allow"
similar_names = "allow"
many_single_char_names = "allow"
cast_precision_loss = "allow"

[profile.dev]
opt-level = 1
debug = "line-tables-only"

[profile.dev.package."*"]
opt-level = 3
```

## `crates/ff-cli/Cargo.toml`

```toml
[package]
name = "ff-cli"
description = "The ff command line for Fast Forward."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
publish.workspace = true

[[bin]]
name = "ff"
path = "src/main.rs"

[dependencies]
clap.workspace = true

[dev-dependencies]
insta-cmd.workspace = true

[lints]
workspace = true
```

## `crates/ff-cli/src/main.rs`

```rust
//! The `ff` command line for Fast Forward.
#![forbid(unsafe_code)]

use std::process::ExitCode;

use clap::Command;

/// Builds the command line definition.
fn cli() -> Command {
    Command::new("ff")
        .about("Fast Forward: the AI+Human DAW")
        .version(env!("CARGO_PKG_VERSION"))
}

fn main() -> ExitCode {
    let _matches = cli().get_matches();
    ExitCode::SUCCESS
}
```

## `crates/ff-cli/tests/cli.rs`

The first run writes the two snapshot files with `INSTA_UPDATE=always cargo nextest run --workspace --locked`; they are committed under `crates/ff-cli/tests/snapshots/`.

```rust
//! Snapshot tests of what `ff` prints.

use std::process::Command;

use insta_cmd::assert_cmd_snapshot;

fn ff() -> Command {
    Command::new(env!("CARGO_BIN_EXE_ff"))
}

#[test]
fn version() {
    assert_cmd_snapshot!(ff().arg("--version"));
}

#[test]
fn help() {
    assert_cmd_snapshot!(ff().arg("--help"));
}
```

## `crates/ff-cli/tests/snapshots/cli__help.snap`

```text
---
source: crates/ff-cli/tests/cli.rs
info:
  program: ff
  args:
    - "--help"
---
success: true
exit_code: 0
----- stdout -----
Fast Forward: the AI+Human DAW

Usage: ff

Options:
  -h, --help     Print help
  -V, --version  Print version

----- stderr -----
```

## `rustfmt.toml`

```toml
edition = "2024"
style_edition = "2024"
newline_style = "Unix"
use_field_init_shorthand = true
use_try_shorthand = true
```

## `clippy.toml`

```toml
allow-unwrap-in-tests = true
allow-panic-in-tests = true
allow-print-in-tests = true
avoid-breaking-exported-api = false
disallowed-methods = [
    { path = "std::time::SystemTime::now", reason = "output must not depend on the clock" },
]
```

## `deny.toml`

```toml
[graph]
targets = ["x86_64-unknown-linux-gnu"]
all-features = true

[advisories]
yanked = "deny"
unsound = "all"
unmaintained = "workspace"

[licenses]
allow = [
    "MIT",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "0BSD",
    "BSL-1.0",
    "CC0-1.0",
    "Unicode-3.0",
]
confidence-threshold = 0.93
unused-allowed-license = "allow"
private = { ignore = true }

[bans]
multiple-versions = "deny"
wildcards = "deny"
allow-wildcard-paths = true

[bans.workspace-dependencies]
duplicates = "deny"
include-path-dependencies = true
unused = "deny"

[sources]
unknown-registry = "deny"
unknown-git = "deny"
```

## `.config/nextest.toml`

```toml
nextest-version = "0.9.152"

[profile.default]
retries = 0
fail-fast = false
slow-timeout = { period = "30s", terminate-after = 2 }
```

## `typos.toml`

```toml
[files]
extend-exclude = ["Cargo.lock", "mise.lock", "*.snap"]

[default.extend-words]
# A crate name, compared in specs/epics/e01-fast-forward-v1/architecture.md.
ratatui = "ratatui"
```

## `.cargo/config.toml`

```toml
[registry]
global-min-publish-age = "3 days"
```

## `.gitignore`

```text
/target
*.snap.new
```

## `tools/check.sh`

```bash
#!/usr/bin/env bash
# The one gate. CI runs these steps and nothing else; run it before every push.
# Usage: tools/check.sh [step ...]   no arguments runs every step in order.
set -euo pipefail
cd "$(dirname "$0")/.."

export CARGO_BUILD_WARNINGS=deny INSTA_UPDATE=no RUSTDOCFLAGS="-D warnings"

step_fmt() { cargo fmt --all --check; }
step_typos() { typos; }
step_unsafe() {
    local file missing=0
    for file in crates/*/src/lib.rs crates/*/src/main.rs; do
        [[ -e $file ]] || continue
        grep -qxF '#![forbid(unsafe_code)]' "$file" || { echo "missing #![forbid(unsafe_code)]: $file"; missing=1; }
    done
    return "$missing"
}
step_deny() { cargo deny --locked check; }
step_shear() { cargo shear --locked --deny-warnings; }
step_clippy() { cargo clippy --workspace --all-targets --all-features --locked -- -D warnings; }
step_test() { cargo nextest run --workspace --all-features --locked; }
step_doc() { cargo doc --workspace --no-deps --document-private-items --locked; }

steps=("$@")
[[ ${#steps[@]} -gt 0 ]] || steps=(fmt typos unsafe deny shear clippy test doc)
for step in "${steps[@]}"; do
    declare -F "step_$step" >/dev/null || { echo "unknown step: $step"; exit 2; }
    echo "==> $step"
    "step_$step"
done
echo "all checks passed: ${steps[*]}"
```

## `.github/workflows/ci.yml`

```yaml
name: ci

on:
  pull_request:
  push:
    branches: [main]
  schedule:
    - cron: "17 6 * * 1" # Mondays: catches new advisories while no pull request is open

permissions:
  contents: read

concurrency:
  group: ci-${{ github.ref }}
  cancel-in-progress: ${{ github.event_name == 'pull_request' }}

env:
  CARGO_INCREMENTAL: "0"
  CARGO_TERM_COLOR: always

jobs:
  lint:
    name: lint (no compile)
    runs-on: ubuntu-26.04
    timeout-minutes: 10
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
        with:
          persist-credentials: false
      - run: rustup toolchain install # reads rust-toolchain.toml
      - uses: jdx/mise-action@7e2b3c3d1450331892809a84e22e30e3f52c1e92 # v5.5.0
        with:
          version: 2026.12.2 # reads mise.toml and mise.lock
      - run: bash tools/check.sh fmt typos unsafe deny shear

  test:
    name: clippy, tests, docs
    runs-on: ubuntu-26.04
    timeout-minutes: 20
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
        with:
          persist-credentials: false
      - run: rustup toolchain install # reads rust-toolchain.toml
      - uses: Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0 # v2.9.3
        with:
          save-if: ${{ github.ref == 'refs/heads/main' }}
      - uses: jdx/mise-action@7e2b3c3d1450331892809a84e22e30e3f52c1e92 # v5.5.0
        with:
          version: 2026.12.2 # reads mise.toml and mise.lock
      - run: bash tools/check.sh clippy test doc

  ci:
    name: ci
    if: always()
    needs: [lint, test]
    runs-on: ubuntu-26.04
    timeout-minutes: 2
    steps:
      - run: test "${{ needs.lint.result }}" = success && test "${{ needs.test.result }}" = success
```
