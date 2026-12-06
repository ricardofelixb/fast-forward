# e07s05 — Filter cutoff as a lane target

## 1. Story

As a musician or an agent, I ask a track what it can automate, put breakpoints on the cutoff of a filter in its
patch, and keep that lane when I try another patch, so that a sweep belongs to the track and not to the patch.

## 2. Type, risk, context

- Type: feature (model, commands). Risk: P1. BCPs: 3.
- Depends on: e07s04 (`automation move` and the `off` status exist).
- Shared reference: `scope.yaml` (decisions on patch targets, on exponential interpolation and on unresolved
  lanes), `ableton-reference.md` rows 5 and 20.

Accepted limits: the only patch target is `cutoff` of a `filter` block; a cutoff lane changes no sound until
e07s06; a lane whose block is gone stays in the project and in `automation list` until it is cleared; a block
ID reused by another filter picks the lane up again; audio tracks have no patch targets.

## 3. Context

A note track holds a patch name; several tracks may hold the same one. Block IDs such as `filter1` are local
to a patch (`crates/ff-core/src/model/patches.rs:57`, `crates/ff-core/src/patch.rs:243`). The catalog
(`crates/ff-core/src/blocks.rs:71`) gives `filter.cutoff` as a float in Hz from 20 to 20000, default 2000.
e07s01 keeps a lane with any target text and refuses `automation set` for every target but `volume`.

Purpose and contract of target resolution: one function takes a project, a track and a target text and returns
the target's unit, range, scale and base value, or nothing. Contract: `volume` always resolves;
`<block>.cutoff` resolves when the track is a note track whose current patch has a block with that ID of kind
`filter`; nothing else resolves. Commands, the list, the file check and (in e07s06) the sound all ask this one
function; no command stores a resolution.

Files touched: `crates/ff-core/src/{model/automation.rs, model/document.rs, model/file.rs, registry.rs}`,
`crates/ff-engine/src/query.rs`, `crates/ff-cli/src/output.rs`,
`crates/ff-core/tests/{automation_targets.rs (new), file.rs}`, `crates/ff-cli/tests/automation_targets.rs (new)`,
`AGENTS.md`.

No new external packages.

### Dependents

- `TrackPatch` assigns a patch name to a note track; `BlockSet` edits the shared patch by `block.param`; patch
  rename rewrites track assignments, removal refuses an assigned patch, and block removal deletes its cables
  (`crates/ff-core/src/model/document.rs:480`, `crates/ff-core/src/model/patches.rs:57`, `:122`,
  `crates/ff-core/src/patch.rs:243`). None of those paths reads lanes, and none may start to: they stay
  unchanged and the lane's status is derived when asked.
- The patch panel edits a shared patch directly, and for a factory patch batches copy, assign and edit
  (`crates/ff-ui/src/patch_panel.rs:45`, `:82`; covered by `crates/ff-ui/tests/patch_nudge.rs:136`). After that
  batch the track is on the copy, whose block IDs equal the factory patch's, so a lane keeps resolving.
- Two tracks sharing a renamed patch, save and load, and the missing-patch refusal are covered by
  `crates/ff-core/tests/patches.rs:23` and stay green.
- A same-kind cross-track clip move uses the destination's patch (`crates/ff-engine/tests/live_clips.rs:65`);
  lanes do not move with clips, so nothing changes there.
- Untested before this story: a lane target across patch reassignment, block removal and block-ID reuse.
- The registry and help snapshots change again (paths and the e08 overlap as in e07s01).

## 5. Requirements

#### ADDED: `automation targets <track>`

Query. `--json` gives `{"track": "t1", "targets": [{"target": "volume", "unit": "dB", "min": -60.0, "max": 6.0,
"scale": "linear", "base": -6.0, "automated": true}, {"target": "filter1.cutoff", "unit": "Hz", "min": 20.0,
"max": 20000.0, "scale": "exponential", "base": 1100.0, "automated": false}]}`: `volume` first, then one entry
per `filter` block of the track's patch in block order. `base` is the block's effective value, default
included. An audio track lists `volume` only. Example `ff automation targets t1`.

#### MODIFIED: `automation set` and `automation move`

**Before:** only `volume` is accepted.

**After:** any target that resolves is accepted, with its own range: a cutoff outside 20 to 20000 is refused
with `invalid_value`. A target that does not resolve is refused with `unknown_target` and the hint
`ff automation targets <track>`, also when an unresolved lane with that target exists. It works on a factory
patch without copying it. `remove`, `clear` and `enable` work on any stored lane, resolved or not.

#### MODIFIED: `Lane::value_at`

**Before:** the value between two points is on a straight line.

**After:** the caller passes the target's scale. For `exponential` the value between points `a` and `b` at the
fraction `t` is `a × (b/a)^t`: equal ratios in equal times. Point values and the holds before and after are
unchanged.

#### MODIFIED: `automation list`

**Before:** every lane has a unit, range and base.

**After:** a lane whose target does not resolve has `"status": "unresolved"` and `null` for `unit`, `min`,
`max`, `scale`, `base` and `value`; the text form marks it `unresolved`. A resolved cutoff lane reports
`"scale": "exponential"` and, with `--at`, the exponential value.

#### MODIFIED: Loading a project

**Before:** only `volume` values are range-checked.

**After:** values of a lane that resolves are checked against its range; a lane that does not resolve is
loaded as it is.

#### MODIFIED: Documents

**Before:** `AGENTS.md` says the target is `volume`.

**After:** it names `automation targets`, the `<block>.cutoff` form, and that a lane never edits the patch.

## 17. Acceptance

The targeted tests below pass and the pull request's full `ci` check is green.

Checked by tests in `crates/ff-core/tests/automation_targets.rs` (new):

- Targets of a track on `warm-pad` are `volume` and `filter1.cutoff` with base 1100; of an audio track,
  `volume` only; of a patch with two filters, both in block order.
- `set t1 filter1.cutoff 0 200` and `… 32 8000` succeed on the factory patch; `Project.patches` and every
  patch's blocks equal those before; `value_at(16)` with the exponential scale is `sqrt(200 × 8000)` within
  1e-9 relative.
- 19 and 20001 are refused with `invalid_value`; `osc1.level`, `filter1.resonance`, `nosuch.cutoff` and a
  cutoff on an audio track are refused with `unknown_target`.
- After `track patch t1 <patch without filter1>` the lane is stored unchanged and reports `unresolved`; `set`
  on it is refused and `remove`, `clear` and `enable` work; `undo` makes it `active` again; assigning the first
  patch again does too.
- `block remove` of `filter1` on a user patch makes the lanes of every track on it `unresolved` and the
  command itself succeeds; adding a filter with that ID again makes them `active`; adding an `osc` with that ID
  leaves them `unresolved`.
- `patch rename` keeps the lane `active`; `patch remove` of the used patch is still refused for its old
  reason.
- Two tracks on one patch can each have a `filter1.cutoff` lane with different points.

Checked in `crates/ff-core/tests/file.rs`: a resolved cutoff lane with a value of 5 is refused with the track
and target in the message; an unresolved lane loads and saves unchanged.

Checked by tests in `crates/ff-cli/tests/automation_targets.rs` (new), with `-p`: `automation targets t1 --json`
prints the documented shape; `automation list --json --at 16` reports the exponential value and scale; an
unresolved lane prints the nulls; `ff commands --json` lists the command.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-core --locked --test automation_targets --test patches --test file
cargo test -p ff-cli --locked --test automation_targets --test commands --test cli
```
