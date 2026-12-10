#!/usr/bin/env bash
# CI runs the full gate on every pull request. Run the steps relevant to your changes locally.
# Usage: tools/check.sh [step ...]   no arguments runs every step in order.
set -euo pipefail
cd "$(dirname "$0")/.."

export CARGO_BUILD_WARNINGS=deny INSTA_UPDATE=no RUSTDOCFLAGS="-D warnings"

step_fmt() { cargo fmt --all --check; }
step_typos() { typos; }
step_unsafe() {
    local file lint missing=0
    for file in crates/*/src/lib.rs crates/*/src/main.rs; do
        [[ -e $file ]] || continue
        lint='#![forbid(unsafe_code)]'
        if [[ $file == crates/ff-clap/src/lib.rs ]]; then
            lint='#![deny(unsafe_code)]'
        fi
        grep -qxF "$lint" "$file" || { echo "missing $lint: $file"; missing=1; }
    done
    return "$missing"
}
step_deny() { cargo deny --locked check; }
step_shear() { cargo shear --locked --deny-warnings; }
step_clippy() { cargo clippy --workspace --all-targets --all-features --locked -- -D warnings; }
step_test() {
    cargo nextest run --workspace --all-features --locked
    cargo test --doc --workspace --locked
}
step_headless() {
    cargo clippy -p ff-cli --no-default-features --all-targets --locked -- -D warnings
    cargo nextest run -p ff-cli --no-default-features --locked
}
step_doc() { cargo doc --workspace --no-deps --document-private-items --locked; }

steps=("$@")
[[ ${#steps[@]} -gt 0 ]] || steps=(fmt typos unsafe deny shear clippy test headless doc)
for step in "${steps[@]}"; do
    declare -F "step_$step" >/dev/null || { echo "unknown step: $step"; exit 2; }
    echo "==> $step"
    "step_$step"
done
echo "all checks passed: ${steps[*]}"
