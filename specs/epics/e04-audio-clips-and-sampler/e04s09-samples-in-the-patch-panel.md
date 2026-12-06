# e04s09 — Samples in the patch panel

## 1. Story

As a player shaping a kit in the window, I see each sampler block's sample in the patch panel, with `missing` when
its file is gone, press `Enter` on the row to type `sample set` with the patch and block filled in, or drop a file
on the panel to load it into the selected sampler, so that changing a sample needs no trip to the terminal.

## 2. Type, risk, context

- Type: feature. Risk: P2. BCPs: 3.
- Depends on: e04s06 (missing state in the window), e04s07 (sampler, `sample set`). Can run in
  parallel with e04s08.
- Shared reference: `specs/epics/e04-audio-clips-and-sampler/architecture.md` §5, §8.

Accepted limits: no waveform or start/end handles in the panel; the sample row is text; there is no browser of
`audio/` or of factory samples (the prompt takes `factory:<name>`; `ff blocks --json` lists the names).

## 3. Context

The patch panel (`crates/ff-ui/src/patch_panel.rs`) lists the selected track's patch blocks and parameters and edits
them with `block set` through `Edit::Set` and `Edit::Prompt`. For a factory patch it asks first and copies
(`FactoryEdit`, which batches `patch new --from`, `track patch` and the edit). e04s07 added the `Sample` parameter
type, shown read-only there. This story makes it editable with `sample set`, routing factory patches through the
same copy question, and shows the missing state from `Status::missing_audio`.

Files touched: `crates/ff-ui/src/{patch_panel.rs, app.rs, keys.rs}`, `crates/ff-ui/tests/patch_panel.rs`,
`README.md` (window keys).

No new external packages.

### Dependents

- `PatchPanel` cursor and `Edit` handling, `FactoryEdit::batch`. Tests: `crates/ff-ui/tests/patch_panel.rs`,
  `patch_nudge.rs`, `patch_picker.rs`.
- `patch_panel::COMMANDS` gains `sample set`; the registry test checks every command the window sends.
- Native file drops need separate backend support. The Wayland backend in winit 0.30.13 does not send file-drop
  events, and e04s06 does not add drop routing.

## 5. Requirements

#### ADDED: sample row

- A `Sample` parameter row shows the file stem, `factory:kick`, or `none`; `missing` in the theme's error colour when
  its reference is in `Status::missing_audio`.
- `Enter` on the row opens the prompt `sample set <patch> <block> `. `Left`/`Right` (the nudge keys) do nothing on
  it.
- On a factory patch, `Enter` asks the e03 copy question; `y` copies the patch, assigns it to the track and opens the
  prompt on the copy.
- Dropping one file on the panel while the cursor is on a sampler block's row (or its `sample` row) sends
  `sample set` for that block, with the same factory copy question; dropping several files uses the first and says so
  in the status line.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-ui/tests/patch_panel.rs` (`egui_kittest`, session on a temp project):

- A project patch with a sampler holding an imported fixture shows its stem; after the file is deleted and the
  status updates, the row shows `missing`.
- `Enter` on the row opens the prompt with `sample set pad sampler1 `; `Right` leaves the value unchanged.
- On the factory `drums` patch, `Enter` on `kick.sample` asks the copy question; `y` gives a project patch
  `drums-1` (the first free `drums-N`, as the nudge copy names it), assigned to the track, and the prompt names it.
- A simulated drop of the FLAC fixture on the panel with the cursor on `sampler1` sets its sample to
  `audio/tone-stereo.flac` in one undo step.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo nextest run -p ff-ui --locked -E 'binary(patch_panel) | binary(patch_nudge)'
```
