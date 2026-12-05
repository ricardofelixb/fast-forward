# e02s01 — Instrument picker

## 1. Story

As a person at the desk, I press one key, move through a list of instruments with the arrow keys and press Enter,
so that giving a track its sound does not mean typing `track patch t1 warm-pad` from memory.

## 2. Type, risk, context

- Type: feature. Risk: P1. BCPs: 3.
- Depends on: nothing in this epic. Builds on e01s10 (window, key table) and e01s12 (patch panel).
- Shared reference: specs/epics/e01-fast-forward-v1/architecture.md §1, §2 and §5.

Accepted limits: the picker makes no sound in this story (e02s02 adds it). The list cannot be filtered by typing.
The picker does not create, copy, rename or delete patches. A click outside the list does not close it. The
status line after a choice is the one `track patch` already gives (`Applied track patch.`).

## 3. Context

After e01 the window has a track list, a piano roll and a patch panel. The selected track is the armed track
(`Status::armed`). The only way to give it another patch is the `:` prompt. The patch panel shows the current
patch's blocks and never changes which patch the track plays.

This story adds a modal list over the window. It reads the patches from the snapshot the same way the patch panel
does (`ff_core::factory_patches()` then `Project::patches()`), which is the order `patch list` prints. It changes
the project only by sending `track patch <track> <patch>` through `SessionHandle::execute`.

Files touched: `crates/ff-ui/src/patch_picker.rs` (new), `crates/ff-ui/src/lib.rs`, `crates/ff-ui/src/app.rs`,
`crates/ff-ui/src/keys.rs`, `crates/ff-ui/tests/patch_picker.rs` (new), `README.md`.

No new external packages.

Reason for Depth: `patch_picker.rs` keeps the list's cursor, its track and its drawing in one place, so `app.rs`
only opens it, forwards keys and runs the command it returns, as it does for `patch_panel.rs`.

Dependents of the code this story changes (no impact map came with the task; found by reading the code):

- `keys::pressed` and the `Action` enum are matched in `App::input` (`crates/ff-ui/src/app.rs`). A new action
  needs an arm there.
- `keys::shortcut_commands` is checked by `shortcuts_name_registry_commands` in `crates/ff-ui/tests/shell.rs` and
  used in `crates/ff-ui/tests/patch_nudge.rs`. Every command the picker sends must come out of it.
- The Keys overlay is drawn from the key tables. On main that is `keys::help()`. The branch
  `work/cleaner-keys-menu-e256ae` replaces it with `crates/ff-ui/src/keys/help.rs`, turns each label into a
  `(key, description)` pair and splits the table into `KEYS` and `TRACK_KEYS`. It also edits
  `crates/ff-ui/tests/shell.rs` and `app.rs` where the overlay is drawn.
- `App::input` decides which keys reach which panel. The piano roll is disabled by one expression in `App::draw`
  (`enabled = !(prompt.active || confirm_quit || overlay.is_some() || help || patch_panel.pending.is_some())`).
- Existing tests that press keys in the window: `crates/ff-ui/tests/` `shell.rs`, `prompt.rs`, `patch_panel.rs`,
  `patch_nudge.rs`, `piano_roll_keys.rs`. None presses `B` today. They must pass unchanged.
- Not covered by any test today: what the single keys do while an overlay is open, other than Esc. This story's
  tests cover that for the picker.

Working beside the keys-menu job: start from main as it is when this story begins. If that branch has merged,
add the picker's rows in the form its tables use and give the picker its own section in the overlay's list of
sections. If it has not, add the rows as main's tables have them, and whichever pull request merges second
rebases. Do not edit `crates/ff-ui/tests/shell.rs`: the picker's tests live in their own file so the two jobs do
not meet there.

Verified details:

- `B` is bound nowhere: not in `KEYS` or `PATCH_KEYS` (`crates/ff-ui/src/keys.rs`), not in the piano roll
  (`crates/ff-ui/src/piano_roll/input.rs`), not in the quit question (S, D) or the factory question (Y, Esc), on
  main and on the keys-menu branch at d8e7623.
- `App::execute` already turns a successful `track patch` into the status line `Applied track patch.` and a
  failure into the red status line.
- The test fixture `crates/ff-ui/tests/fixtures/patch.rs` gives `session()`, `execute()`, `frame()` and `press()`
  for a window without audio or MIDI and with one track.

## 5. Requirements

#### ADDED: Open and close (`crates/ff-ui/src/app.rs`, `crates/ff-ui/src/keys.rs`)

- `B` opens the instrument picker for the selected track, whichever panel has focus.
- `B` again or Esc closes it and changes nothing.
- With no track in the project, `B` opens nothing and the status line says `Add a track first (A).`
- `B` does nothing while the prompt, the Keys overlay, the command output, the quit question or the factory patch
  question is up. In the prompt it types the letter.
- While the picker is open no other shortcut acts: not the transport keys, the track keys, Tab, `:`, `?`, `Q`,
  the piano roll's keys or the patch panel's keys. The piano roll does not take the mouse.
- The picker belongs to the track that was selected when it opened. If another client removes that track, the
  picker closes and the status line says `Track t1 is gone.` with that track's ID.

#### ADDED: The list (`crates/ff-ui/src/patch_picker.rs`)

- One row per patch: the factory patches in kit order, then the project's patches in the order they were made.
  This is the order of `ff patch list`.
- A heading names the track: `Instrument  t1 lead`. A last line gives the keys: `Enter choose  Esc close`.
- Each row is `{cursor} {current} {name}  {kind}`: `>` on the highlighted row, `*` on the patch the track plays
  now, the name padded so the kinds line up, and `factory` or `project`.
- The picker opens with the highlight on the track's current patch.
- It is drawn from the snapshot every frame. A patch another client adds, renames or removes, and a `track patch`
  from another client, show on the next frame. If the highlighted patch disappears, the highlight stays on the
  same row number, or the last row when the list got shorter.
- When the list is taller than the window allows, it scrolls and the highlighted row stays visible.

| Key | Does |
| --- | --- |
| Up, K | Highlight the previous row; stays on the first |
| Down, J | Highlight the next row; stays on the last |
| Home, End | Highlight the first or last row |
| Enter | Give the track the highlighted patch and close |
| Esc, B | Close |

Up, Down, J and K repeat while held.

#### ADDED: Choosing (`crates/ff-ui/src/app.rs`)

- Enter sends `track patch <track> <name>` for the picker's track and the highlighted patch, through
  `SessionHandle::execute`, and closes the picker. It is one undo step, and `Ctrl+Z` afterwards gives the track
  its previous patch back.
- Enter on the patch the track already plays closes the picker and sends nothing.
- A click on a row does what moving to it and pressing Enter does.
- If the command fails, the picker stays open and the status line shows the error in red.
- The patch panel, when visible, shows the newly chosen patch on the next frame, as it does after any
  `track patch`.

#### ADDED: Look (`crates/ff-ui/src/patch_picker.rs`)

- The picker is a box in the middle of the window, 44 characters wide, with a 1 px border in the theme's `muted`
  colour, the theme's background, no title bar, no rounded corners and no shadow.
- The highlighted row has the selected-row look of the track list. Text is the mono face at the window's size,
  on the character grid.
- No colour literal: every colour comes from `Palette`, so a theme change repaints the picker like the rest of
  the window.

#### MODIFIED: Key table (`crates/ff-ui/src/keys.rs`)

**Before:** the key tables hold the window's shortcuts and the patch panel's keys. `shortcut_commands()` returns
the commands they send. The Keys overlay lists them.

**After:** the tables also hold `B` (`Choose instrument`) with the track keys, and the picker's own keys as their
own group, the way the patch panel's keys are a group. `shortcut_commands()` also returns the picker's commands
(`track patch`). The Keys overlay lists the `B` row and the picker's rows, built from the tables with no key text
written a second time.

#### MODIFIED: README (`README.md`)

**Before:** "Open the window" lists the keys and says the prompt is how a track gets a patch.

**After:** the key table has `B`, and a short "Choose an instrument" part gives the picker's keys.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked with `egui_kittest` and a real session, in `crates/ff-ui/tests/patch_picker.rs`:

- `B` shows the heading with the track's ID and name, the six factory patches and a project patch made with
  `patch new`, in `patch list` order, with `*` and `>` on the track's current patch.
- Down then Enter gives the track the next patch: the snapshot shows it, the undo depth grew by one, the picker
  is gone. `undo` through the handle restores the previous patch.
- Enter on the current patch, Esc, and `B` each close the picker with the revision and undo depth unchanged.
- Up on the first row and Down on the last row stay there. Home and End reach the first and last row. J and K
  move like Down and Up.
- A second handle's `patch new` appears in the open picker. A second handle's `track patch` moves the `*`. A
  second handle's `track remove` of the picker's track closes it with the status line naming the track.
- In a project with no track, `B` shows the status line message and no picker.
- With the picker open, `A` adds no track, Space does not start playback, `Q` does not ask to quit and `:` does
  not open the prompt.
- With the prompt open, `B` types into the prompt and opens no picker.
- Clicking a row assigns that patch and closes the picker.
- The Keys overlay (`?`) shows `Choose instrument`.
- `shortcuts_name_registry_commands` in `crates/ff-ui/tests/shell.rs` still passes without being edited.

Checked by hand on this machine:

- `omarchy agent look app --keys "b" --out /tmp/ff-picker.png -- target/debug/ff open --no-audio --no-midi song.ffp`
  shows the picker on the character grid with sharp corners, readable in a dark and a light theme.
- With sound on, `B`, Down, Enter on a track with notes changes what `Space` plays, and `Ctrl+Z` changes it back.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --test patch_picker
cargo test -p ff-ui --test shell
bash tools/check.sh
```
