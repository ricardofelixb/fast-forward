# e10s05: Search the picker by typing

## 1. Story

Type a search in B without changing a track or triggering global shortcuts.

5 BCPs. Risk P1. Depends on: e10s04. One PR. No new packages.

Accepted limits: No saved queries, fuzzy matching or OS-wide search bindings.

## 3. Context and dependents

Patch picker, app modal dispatch, keys.rs and keys/help.rs consume the same egui events; use prompt.rs as the text focus precedent. Dependents: instrument picker tests, help, transport and global shortcuts underneath the modal. Missing regression: a text event plus keydown in one frame and a previously highlighted row filtered away. UX reference: Live 12 Working with the Browser, Searching for Files and Previewing Files (link in scope).

## 5. Requirements

#### ADDED: Search the picker by typing

**Before:** List shortcuts consume letters including B, J and K; B has no text field.

**After:** Type a search in B without changing a track or triggering global shortcuts.
Open in results focus. Slash or Ctrl+F enters the text field without inserting the shortcut. Keep active category; reuse the CLI matcher on every text change. In text focus letters (including b/j/k), spaces, edits and paste are text only. Down or Enter moves focus to results without assignment; Enter in results assigns. Esc with query clears it and returns to results, otherwise closes. Typing never auditions. Prefer current ID if still matched, otherwise first result. With no results show “No matching sounds”; Enter, Space and clicks cannot choose or preview a stale row. Clearing restores scoped order.

## 17. Acceptance

Add patch_search.rs tests for focus entry/exit, paste, space, b/j/k, Backspace, all whitespace, mixed-case intersection, zero results, recovery, no undo/preview on typing and one assignment after returning to results. Add tools/shot/library-search.scene and library-empty.scene. Inspect dark and light images of each for visible query, active category, focus, selection or empty message and footer.

### Verification Script

```bash
set -euo pipefail
cargo nextest run -p ff-ui --locked -E 'binary(patch_search) | binary(patch_picker) | binary(patch_library)' && bash tools/shot.sh library-search library-empty && test -s target/shots/library-search-dark.png && test -s target/shots/library-empty-light.png
```
