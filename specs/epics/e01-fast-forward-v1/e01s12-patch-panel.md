# e01s12 — Patch panel

## 1. Story

As a person at the desk, I open a panel that shows the selected track's patch as text (its blocks, their values
and the cables) and nudge a value with the arrow keys while I listen, so that I can see what the agent built and
make the small changes myself.

## 2. Type, risk, context

- Type: feature. Risk: P1. BCPs: 3.
- Depends on: e01s11.
- Shared reference: `specs/epics/e01-fast-forward-v1/architecture.md` §2 and §4.

Accepted limits: the panel changes values only; adding and removing blocks and cables stays with the prompt
and the shell; no knobs, no graph drawing, no mouse editing of values; the panel shows one patch, the selected
track's.

## 3. Context

After e01s11 a patch can be read with `patch show` at the prompt and changed with `block set`, one typed line at
a time. This story adds a text panel on the right of the body that draws the patch from the snapshot and the
block catalog (e01s04, e01s05) and sends `block set` from the keyboard. It adds no command.

Files touched: new `crates/ff-ui/src/patch_panel.rs`, `crates/ff-ui/src/{app.rs, keys.rs}`, `README.md`.

No new external packages.

## 5. Requirements

#### ADDED: Patch panel (`ff-ui/src/patch_panel.rs`)

- `I` shows or hides the panel, at a fixed width in characters on the right of the body. Tab moves focus through
  the visible panels: track list, piano roll, patch panel.
- Content, top to bottom: the patch name, with `(factory)` when it is one; each block as a heading (`filter1
  filter`) followed by one row per parameter with its name, value and unit as the catalog gives them; then
  `CABLES` with one row per cable as `from → to` and its amount and unit when it has one.
- The panel redraws from the snapshot, so a `block set` from the shell shows on the next frame, and it follows
  the selected track.
- A patch longer than the panel scrolls; the row under the cursor stays visible.

#### ADDED: Keys with the panel focused

| Key | Does |
| --- | --- |
| Up, Down | move the row cursor through the parameter rows |
| Left, Right | nudge the value down or up by a small step (`block set`) |
| Shift+Left, Shift+Right | nudge by a large step |
| Enter | prompt filled with `block set <patch> <block>.<param> ` to type an exact value |

- Steps come from the catalog entry of the parameter. Unit `Hz` or `s`: 5 % of the value, 25 % with Shift.
  Other numbers: 1/100 of the range, 1/10 with Shift. Whole numbers: 1, and 12 with Shift when the range is
  wider than 24. A parameter with named values moves to the previous or next one.
- A nudge never leaves the parameter's range: at the limit it sends nothing.
- Each nudge is one `block set`, one undo step.
- On a factory patch the first nudge does not fail silently. The status line asks
  `<patch> is a factory patch: y copies it to <patch>-<n> and edits the copy, Esc cancels`. On `y` one `batch`
  runs `patch new <patch>-<n> --from <patch>`, `track patch <t> <patch>-<n>` and the `block set`, where `<n>` is
  the lowest number that gives a free name. That is one undo step.
- The key table of e01s10 gains these rows, so the `?` overlay lists them.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked with `egui_kittest` and a real session:

- With a track on a copy of `init`, the panel lists `osc1`, `filter1`, `env1`, `amp1` with every catalog
  parameter of each, and the cables of the patch.
- Right on `filter1.cutoff` at 2000 Hz sets it to 2100 Hz; Shift+Left from 2000 Hz sets it to 1500 Hz; each is
  one undo step.
- Right on `filter1.cutoff` at 20000 Hz sends nothing.
- Right on `osc1.wave` moves to the next named value, and `osc1.octave` moves by 1.
- A `block set` through a second `SessionHandle` clone shows in the panel on the next frame.
- On a track that uses the factory patch `init`, Right asks the question; Esc changes nothing; `y` leaves the
  project with a patch `init-1`, the track on it, and the nudged value; one `undo` reverts all three.
- Selecting another track shows that track's patch.
- Every command name the panel sends exists in the registry.

Checked by hand on this machine:

- With a pad playing in a loop, focus the panel, hold Left on the filter cutoff: the sound gets darker with no
  clicks, and `ff measure --json` afterwards reports a lower `centroid_hz` than before.
- `omarchy agent look app --keys "i" --out /tmp/ff-patch.png -- target/debug/ff open --no-audio --no-midi song.ffp`:
  the panel is readable in a dark and a light theme and lines up on the character grid.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
```
