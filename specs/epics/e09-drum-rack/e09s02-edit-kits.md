# e09s02: Author and share a beat map from ff

ADDED: `kit new NAME [--from KIT]`, `kit list`, `kit show KIT`, `kit rename KIT NAME`, `kit remove KIT`, `kit pad set KIT NOTE PATCH [--pitch P] [--label L]`, `kit pad remove KIT NOTE`. Use the existing registry's Edit/Query, pitch and text types, typed Command variants and document dispatch; expose deterministic human and JSON output, examples in `ff commands --json`, live IPC, `-p` and batch edits. `kit new --from` copies the map but shares patch references. Replacing only PATCH retains label and play pitch; new pad defaults to play pitch MIDI 60 and label equal to the target's short name. Removing an absent pad is a diagnostic, not a successful edit.

MODIFIED: Before, `track patch` and `track add --patch` validate a graph. After, use the shared resolver for either sound, note tracks only. Patch graph/block/cable operations on kits explain how to inspect the pad; copy-first guidance names `kit new --from` for factory kits. Keep patch new/import/export semantics patch-only. In `patch list` preserve direct tracks and add sorted kit/pad users; `kit list/show` report origin, stable reference, direct track IDs and ordered pads. These are functional inspection queries, not a second searchable catalog. State JSON reflects the saved model.

Impact: registry.rs, model/document.rs, model/patches.rs, engine query.rs `patch_list`, session dispatch, cli output/patches.rs, command snapshots, patch picker consumers of old query shape. Previously untested: references solely from unused kits, same-name qualified rows and undo across multiple tracks sharing one kit.

Accepted limits: editing a shared project kit changes all assigned tracks. Copy and assign the copy to isolate one track.

## 17. Acceptance
Via disk CLI create an empty map, add and replace a pad, assign it twice, copy it, reassign one track, inspect both and reopen. Compare note IDs, pitch, velocity, timing, loops and clip IDs byte for byte. Assert factory edit, kit-as-pad, audio-track assignment and in-use deletion fail without changes. In a no-device session, successful batch is one undo/redo step; bad last line leaves project and revision unchanged. Review updated text/JSON command snapshots.
