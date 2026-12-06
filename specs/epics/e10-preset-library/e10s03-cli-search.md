# e10s03: Filter and search sounds from the command line

## 1. Story

Filter patch list and audition or assign the exact returned ID using the existing commands.

5 BCPs. Risk P1. Depends on: e10s02. One PR. No new packages.

Accepted limits: No new command hierarchy, ranking, fuzzy matching or required kit definitions.

## 3. Context and dependents

Reason for Depth: one core query and preview policy let B call exactly the same operations. Change ff-core registry.rs and model/document.rs query matches, ff-engine query.rs/session.rs, ff-cli output/patches.rs. Dependents: command help/commands text and JSON snapshots, batch/prompt parser, engine audition, picker. Missing tests: mixed terms and filter intersection, collision IDs, note override versus omission. Review intentional snapshot changes with the repo update procedure; never hide output differences.

## 5. Requirements

#### MODIFIED: Filter and search sounds from the command line

**Before:** patch list returns name, factory and track IDs. Registry parsing supplies C4 before audition can tell if pitch was omitted.

**After:** Filter patch list and audition or assign the exact returned ID using the existing commands.
Add --category, --kind, --origin and --search to patch list. AND filters; split trimmed search on whitespace, case-fold, match each token as substring in any of name/category/tags, preserve catalog order. Blank query is unrestricted; unknown enum is an error; no matches returns success with an empty array and clear text. Preserve the patches envelope and old fields; add id, origin, kind, category, tags and preview. Print ID, origin and kind so equal names are distinguishable. Factory ID is factory:<name>; bare names remain accepted. A used track belongs to exactly one row. Use the resolver in track patch and patch audition. Preserve explicit --pitch/--vel/--length; represent omitted options until applying core preview defaults. For melodic CLI defaults use C4, velocity 100, one beat. Audition remains live only, no history, project edits or transport starts.

## 17. Acceptance

Use ff-core filter tests and ff-cli/tests/library.rs for case, two terms in different fields, whitespace, zero rows, invalid filters, note vs audio track assignment, legacy bare lookup, both colliding IDs and query track usage. Check deterministic text/JSON and live preview vs undo state. Test kind kit returns no entries in a patch-only fixture.

### Verification Script

```bash
set -euo pipefail
cargo nextest run -p ff-core --locked -E 'test(filter)' && cargo nextest run -p ff-cli --locked -E 'binary(library) | binary(commands) | binary(audition) | binary(patches)'
```
