# e10s02: Old projects keep loading as the library grows

## 1. Story

Open an old project unchanged even when a factory patch or kit acquires its project patch’s name.

3 BCPs. Risk P0. Depends on: e10s01. One PR. No new packages.

Accepted limits: No retrospective rewrite, escaping, cross-version downgrade guarantee or new project naming syntax.

## 3. Context and dependents

Reason for Depth: one resolver for all reference consumers avoids resolving a name to different graphs for editing and rendering. Audit model/patches.rs lookup, rename/remove, model/document.rs assignments, model/file.rs load, track add, DSP graph selection and engine/media.rs raw name comparisons. Include patch_panel read-only detection, picker current row, query track usage and show/copy/export/audition. Untested path: valid pre-growth file, matching display names, differing origins, plus an explicit factory reference saved to disk.

## 5. Requirements

#### MODIFIED: Old projects keep loading as the library grows

**Before:** Project::patch is factory first; normalize seeds a name set with factory entries and rejects a project patch of the same name.

**After:** Open an old project unchanged even when a factory patch or kit acquires its project patch’s name.
Coordinate with e09s01: whichever lands second extends the same resolver. Resolve origin before checking kind; do not fall back to the other origin on a wrong kind. Parse references separately from literal names. Bare resolves local first, then factory; factory:<name> only resolves factory. check_name in ff-core/src/patch.rs accepts 1–32 lowercase ASCII letters, digits and hyphens, so colon cannot collide with a valid legacy name. Validate the suffix, not the whole reference. Reject empty, repeated or unknown prefixes, invalid literals and missing targets. Keep duplicate local names invalid. Keep new/import/rename destination rules for reserved factory names; existing shadowing local patches remain editable, exportable, copyable and removable under normal use checks. Do not rewrite on open or normalize. Preserve bare unopposed factory references and defaults. Store explicit factory assignments verbatim even without a collision. Compare resolved identities for usage/selection/no-op, but do not discard an explicit CLI request to persist qualification. B chooses by ID, not label; the current row can close without editing.

## 17. Acceptance

Add shadow-named tests with a synthetic catalog addition or a frozen pre-growth fixture. Assert graph identity on load and render, no dirty state or disk mutation on open, both rows with different IDs and accurate track usage. Assign factory:reed-bass explicitly, save/reopen, rename the local, undo and recheck both tracks. Test read-only factory vs editable local, qualified unknown errors, invalid colon names (including imports), duplicate local failure, legacy bare init and all six old references. Exercise panel/media behavior rather than trusting the parser alone.

### Verification Script

```bash
set -euo pipefail
cargo nextest run -p ff-core -p ff-engine --locked -E 'test(shadow)' && cargo nextest run -p ff-core --locked -E 'binary(file) | binary(patches)'
```
