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

## Driving `ff`

- Start with `ff commands --json` for the supported commands, parameters, and examples.
- Read the project with `ff -p song.ffp state --json`. Use `track list --json` or `note list t1 --json` for a narrower view.
- Use track IDs (`t1`) and project-wide note IDs (`n1`), not names or list positions.
- Times are in quarter-note beats, tempo in BPM, and track volume in dB. Pitch is a note name (`C4`) or a MIDI number (0–127). Velocity is 1–127, default 100.
- For many edits, send JSON lines to `ff -p song.ffp batch`. Each line has a `cmd` and an `args` object, e.g. `{"cmd":"note add","args":{"track":"t1","pitch":"C4","start":0,"length":1}}`. Blank lines and `#` comments are skipped. Batch saves once if every edit succeeds and leaves the file untouched otherwise.
- Separate `ff -p` invocations don't share undo history.

### Measuring changes

- Run `ff -p song.ffp measure --json` before and after an edit. Add `--track t1` to measure that track alone, even if muted.
- A lower `centroid_hz` means a darker sound. Keep `peak_dbfs` below -1 and `clipped_samples` at 0.
