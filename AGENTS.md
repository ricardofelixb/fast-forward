# Working on Fast Forward

- Run `bash tools/check.sh` before every push. Change the gate, not the workflow, when adding a check.
- Never weaken a lint, a rule in `deny.toml`, or a snapshot to make a check pass without explaining why in the pull request.
- Suppress a lint only on the smallest item with `#[expect(lint, reason = "why")]`. Never use `#[allow]`.
- Do not write `unsafe`. Keep `#![forbid(unsafe_code)]` in every crate root. Put a module with children in `name.rs` beside `name/`, not in `name/mod.rs`.
- Do not call `unwrap()` outside a `#[test]` function. Use `expect("why this holds")` only for an invariant.
- Nothing prints except through the output code in `ff-cli`. Keep output deterministic: no clock, no hash-map iteration order, and no absolute paths in snapshots.
- Declare dependency versions as `major.minor` in `[workspace.dependencies]` and inherit them in member crates. Run the `deny` step for each new dependency.
- Open one pull request per story.

To accept an intentional CLI change, run `INSTA_UPDATE=always cargo nextest run --workspace --locked`. Review the diff and commit the changed snapshots with the output change. The gate never updates snapshots.

After reading the release notes, bypass the three-day dependency cooldown for one crate with `CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow cargo update <crate> --precise <version>`. Review `Cargo.lock` and run the gate.
