# e10s04: Browse the picker by category

## 1. Story

Browse by category with Left/Right or a clickable category selector; All is the default and Project restricts origin. Use core category/order/filter data, not a second menu registry. Show name, origin, kind, category and current mark. Preserve identity on refresh, otherwise clamp. Open on the armed note track’s current entry, stay bound to that track, close safely if removed. Preserve existing list keys, auto-preview on intentional movement, Space repeat, click/Enter assignment, Esc/B cancellation. Use qualified factory IDs on new B assignments. Read preview from the selected entry plus the opening track context.

5 BCPs. Risk P1. Depends on: e10s03. One PR. No new packages.

Accepted limits: Keep modal and keyboard binding B; no separate library window or rack dependency.

## 3. Context and dependents

Change ff-ui/src/patch_picker.rs, app.rs, keys.rs and keys/help.rs; update tests/patch_picker.rs and add patch_library.rs. Dependents: patch panel and help text, engine audition, CLI query and track patch. Existing tests cover row movement and undo but not same-name entries, filter changes across refresh or a scrolling categorized list.

## 5. Requirements

#### MODIFIED: Browse the picker by category

**Before:** The modal holds a row index and name in the armed track’s flat list.

**After:** Browse by category with Left/Right or a clickable category selector; All is the default and Project restricts origin. Use core category/order/filter data, not a second menu registry. Show name, origin, kind, category and current mark. Preserve identity on refresh, otherwise clamp. Open on the armed note track’s current entry, stay bound to that track, close safely if removed. Preserve existing list keys, auto-preview on intentional movement, Space repeat, click/Enter assignment, Esc/B cancellation. Use qualified factory IDs on new B assignments. Read preview from the selected entry plus the opening track context.

## 17. Acceptance

Compare ordered IDs with core/CLI for All, category and Project. Choose both shadowing entries and check track ID and undo; previews never assign. Test empty category, removed track, short window and click isolation. Extend help and add tools/shot/library.scene. Open both target/shots/library-{dark,light}.png and check selection, origin and full key hint are legible.

### Verification Script

```bash
set -euo pipefail
cargo nextest run -p ff-ui --locked -E 'binary(patch_picker) | binary(patch_library)' && bash tools/shot.sh library && test -s target/shots/library-dark.png && test -s target/shots/library-light.png
```
