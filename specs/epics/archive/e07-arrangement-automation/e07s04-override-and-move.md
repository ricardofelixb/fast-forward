# e07s04 — Switch a lane off and on, and move a breakpoint

## 1. Story

As a musician or an agent, I switch a lane off to hear the track at its base value and on again without losing
a breakpoint, and I move one breakpoint in time or value with one command, so that I can compare and adjust a
fade.

## 2. Type, risk, context

- Type: feature (commands). Risk: P1. BCPs: 3.
- Depends on: e07s03 (lanes heard offline and live).
- Shared reference: `scope.yaml` (decision "Override is an explicit `enabled` flag"), `ableton-reference.md`
  rows 8, 11 and 16.

Accepted limits: changing the base value (`track volume`, the mixer's fader) never switches a lane off, unlike
Live; there is no "re-enable all" command; `automation move` does not remove a neighbour it would pass.

## 3. Context

e07s01 stores `enabled` on every lane as `true` and e07s02 and e07s03 already ignore a lane that is not
enabled. Nothing can set the flag yet, and moving a point takes a `remove` and a `set`, two undo steps unless
batched.

Files touched: `crates/ff-core/src/{registry.rs, model/document.rs, model/automation.rs}`,
`crates/ff-engine/src/query.rs`, `crates/ff-cli/src/output.rs`,
`crates/ff-core/tests/automation_override.rs (new)`, `crates/ff-dsp/tests/automation_override.rs (new)`,
`crates/ff-engine/tests/live_automation_override.rs (new)`, `crates/ff-cli/tests/automation_override.rs (new)`,
`AGENTS.md`.

No new external packages.

### Dependents

- Two more arms in `Project::apply` and two more rows in the registry; the help snapshots in
  `crates/ff-cli/tests/snapshots/` change again (see e07s01's Dependents for the paths and the e08 overlap).
- `live_changes` (`crates/ff-dsp/src/mixer.rs:661`) already compares lanes from e07s03; `enabled` is part of
  that comparison, so the flag needs no new `Change`.
- The mixer view and `ff mixer` read `volume_db` (`crates/ff-engine/src/query.rs:55`,
  `crates/ff-ui/src/mixer_view/controls.rs:99`) and keep doing so.
- Untested before this story: a lane that is present and has no effect.

## 5. Requirements

#### ADDED: `automation enable <track> <target> [on|off]`

Edit. Sets the lane's `enabled`; without `on` or `off` it flips it, as `track mute` does. Refused with `no_lane`
when the track has no such lane. One undo step. Example `ff automation enable t1 volume off`.

#### ADDED: `automation move <track> <target> <beat> [--to B] [--value V]`

Edit. Changes the beat, the value or both of the point at `<beat>`. Refused with `no_point` when there is none,
`point_exists` when another point is at `--to`, `invalid_value` as for `set`, and when neither flag is given.
The points stay sorted. One undo step. Example `ff automation move t1 volume 32 --to 24 --value -48`.

#### MODIFIED: `automation list`

**Before:** `status` is always `"active"`.

**After:** `status` is `"off"` for a lane that is not enabled, and the text form marks it `off`. `--at` still
reports the lane's own value.

#### MODIFIED: Sound of a lane that is off

**Before:** every stored lane is enabled.

**After:** a lane that is off has no effect offline or live: the track uses its base value. Switching a lane
while playing moves the gain over 10 ms, as any lane edit does.

#### MODIFIED: Documents

**Before:** `AGENTS.md` lists `automation set`, `remove`, `clear` and `list`.

**After:** it also names `automation enable` as the way to hear the base value and `automation move`.

## 17. Acceptance

The targeted tests below pass and the pull request's full `ci` check is green.

Checked by tests in `crates/ff-core/tests/automation_override.rs` (new): `enable off`, `on` and the flip set the
flag and keep the points; `move --to` re-sorts and keeps the value; `move --value` keeps the beat; both flags
change both; each refusal returns its code and changes nothing; each command is one undo step; the flag
survives save and load.

Checked by tests in `crates/ff-dsp/tests/automation_override.rs` (new): a project with a lane that is off
renders byte-identically to the same project with no lane; switched on again it renders as in e07s02.

Checked by tests in `crates/ff-engine/tests/live_automation_override.rs` (new): while a held note plays under a
lane at −30 dB with base volume 0, `automation enable … off` brings the level to the base within 10 ms, `on`
brings it back, and `undo` after `off` restores the lane's level.

Checked by tests in `crates/ff-cli/tests/automation_override.rs` (new), with `-p`: after `enable … off`,
`automation list --json` reports `"enabled": false, "status": "off"` and `measure --track t1` equals the
measurement with no lane; `ff commands --json` lists both commands.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-core --locked --test automation_override
cargo test -p ff-dsp --locked --test automation_override
cargo test -p ff-engine --locked --test live_automation_override
cargo test -p ff-cli --locked --test automation_override --test commands --test cli
```
