# e06s01 — A screenshot check for the window

## 1. Story

As someone changing how the window looks, I run `bash tools/shot.sh` and get pictures of the real window under a
dark and a light theme, with a check that the expected theme colours are on screen, so that every visual change
in this epic is seen in both themes before it is merged.

## 2. Type, risk, context

- Type: tooling. Risk: P2. BCPs: 3.
- Depends on: nothing. It needs no code from e04 or e05 and can run while they are in flight.
- Shared reference: `specs/epics/e06-ui-detail-pass/scope.yaml` (decision on counting exact theme colours).

Accepted limits: the check runs on a machine with `sway`, `grim`, `wtype` and ImageMagick (`magick`) and is not a
step of `tools/check.sh` or of CI; it checks which colours appear and how many pixels have them, not where they
are, so the pictures are still looked at by a person or an agent; sessions open no audio or MIDI device.

## 3. Context

There is no screenshot tooling in the repository. e03s06 and e03s10 said "screenshots in a dark and a light theme
checked by hand". The window is tested through `egui_kittest` (`crates/ff-ui/tests/fixtures/roll.rs`), which sees
shapes, not the picture the compositor shows.

Tried on the development machine on 2026-12-05, and it works: `sway` started with `WLR_BACKENDS=headless
WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1`, `--unsupported-gpu`, its own `XDG_RUNTIME_DIR` (mode 0700) and a
config holding `output HEADLESS-1 resolution 1280x720` and `default_border none`; then `ff open song.ffp --no-audio
--no-midi` with `WAYLAND_DISPLAY` set to that compositor's socket and `HOME` set to a temporary directory holding
`.local/state/omarchy/current/theme/colors.toml`; `ff track add` and `ff clip add` from a second shell reach the
session because the socket lives under the private `XDG_RUNTIME_DIR` (`ipc::socket_path`,
`crates/ff-engine/src/ipc.rs:40`); `grim` writes a 1280×720 PNG in which a flat fill has the theme's exact colour
(3,963 pixels of the accent `#1E66F5` for one clip under catppuccin-latte). The window reads its theme, font size
and drawer height from `HOME` and `XDG_STATE_HOME` (`crates/ff-ui/src/watch.rs`, `crates/ff-ui/src/drawer.rs:31`).
Keys were tried too: the headless seat has no keyboard until `wtype` connects, so `wtype a` sent at once is lost,
while `wtype -s 400 a` (a 400 ms pause before the key) reaches the window and adds a track.

Purpose and contract: one script every later story of this epic calls in its verification. Contract: it never
touches the user's session, theme, state or running `ff`; it leaves no process or temporary directory behind, also
when it fails. Keep the pictures. Exit nonzero for a missing tool, a failed step or a failed expectation.

Files touched: `tools/shot.sh` (new), `tools/shot/dark.toml`, `tools/shot/light.toml`, `tools/shot/base.scene`,
`tools/shot/keys.scene` (all new), `README.md`, `AGENTS.md`. `target/` is already ignored.

No new external packages.

### Dependents

None: nothing calls the script yet. Every later story of this epic adds one scene file and runs it.

## 5. Requirements

#### ADDED: `tools/shot.sh`

- `bash tools/shot.sh [scene ...]` runs the named scenes, or every `tools/shot/*.scene` when none is named, each
  under `dark` and `light`. An unknown scene name fails before anything starts.
- It builds `ff` with `cargo build --locked -p ff-cli` and runs that binary.
- For each scene and theme it starts a private headless sway as described in the context, a temporary `HOME` with
  the fixture theme in place and `XDG_STATE_HOME` and `XDG_CONFIG_HOME` inside it, launches `ff open --no-audio
  --no-midi`, waits until `ff status --json` answers (at most 10 seconds), saves a fresh project inside the
  temporary directory, plays the scene, waits for the window to settle, and writes
  `target/shots/<scene>-<theme>.png` at 1280×720.
- Use only the Wayland socket created by the nested sway. Do not inherit the parent display or sway socket
  for `ff`, `wtype` or `grim`. Poll for the private socket and fail on timeout.
- Check the scene's expectations, quit `ff` with `ff quit --force`, stop sway and remove the temporary
  directory. The cleanup trap acts on this run's child processes and private sockets only, including on failure
  or interrupt.
- A failure names the scene, the theme and the line of the scene that failed, and for a failed expectation the
  colour, the pixels counted and the pixels required. The script goes on to the remaining scenes and exits
  nonzero at the end if any failed.
- A missing `sway`, `grim`, `wtype` or `magick` fails at once with the name of the missing tool.
- Every picture is checked to be 1280×720 and to contain the theme's `background` colour, so a window that never
  appeared fails.

#### ADDED: Scene files (`tools/shot/<name>.scene`)

One step per line; blank lines and lines starting with `#` are skipped. A line that is none of these fails the
scene.

- `ff <arguments>`: runs `ff` against the scene's session; a nonzero exit fails the scene.
- `key <name>`: presses a named key in the window (`wtype -s 400 -k <name>`, for example `key Return`). A name
  may carry modifiers joined with `+`, as in `key ctrl+minus` (`wtype -s 400 -M ctrl -k minus -m ctrl`); the
  modifiers are `ctrl`, `shift` and `alt`.
- `type <text>`: types text into the window (`wtype -s 400 <text>`).
- `wait <seconds>`.
- `expect has <colour key> [pixels]`: after the screenshot, at least that many pixels (default 1) have exactly the
  colour the theme gives that key.
- `expect lacks <colour key>`: no pixel has that colour.

#### ADDED: Fixture themes (`tools/shot/dark.toml`, `tools/shot/light.toml`)

- Each is a complete Omarchy `colors.toml` (every key of
  `~/.local/state/omarchy/current/theme/colors.toml`: `mode`, `accent`, `selection`, `muted`, the four
  backgrounds, the four foregrounds, `red`, `yellow`, `orange`, `green`, `cyan`, `blue`, `magenta`, `brown` and the
  `bright_` colours), with `mode = "light"` in the light one.
- Within a file no two keys share a colour, so a pixel count names one key. The colours are plausible for a dark
  and a light theme so the pictures can be judged by eye.

#### ADDED: The `base` and `keys` scenes

- `base`: adds two tracks and a four-bar clip with a few notes on the first; expects `accent` (the clip, at least
  500 pixels) and `dark_background` (the ruler).
- `keys`: adds one track, presses `a` (track focus: add a track), then runs `ff track mute t2`, which fails unless
  the key reached the window; then presses `Tab` and `ctrl+minus` twice (timeline focus: zoom out), so a modifier
  key is sent at least once.

#### MODIFIED: Documents

**Before:** README.md and AGENTS.md do not mention screenshots.

**After:** AGENTS.md "Working on Fast Forward" gains one rule: run `bash tools/shot.sh <scene>` and look at both
pictures for any change to how the window looks, and add or extend a scene for it. README.md's Verification section
names the script, its four tools and where the pictures go.

## 17. Acceptance

`bash -n tools/shot.sh` and the pull request's full `ci` check pass.

Checked by running the script on the development machine:

- `bash tools/shot.sh base keys` exits 0 and writes `base-dark.png`, `base-light.png`, `keys-dark.png` and
  `keys-light.png` under `target/shots/`, each 1280×720.
- With `expect has red 100000` added to a copy of `base`, the script exits nonzero and prints the scene, the
  theme, the colour, the count and the requirement.
- With `ff track mute t9` added to a copy of `base`, the script exits nonzero and names that line.
- `bash tools/shot.sh nosuch` exits nonzero without starting sway.
- After each of those runs no `sway` or `ff` process started by the script is left, the temporary directory is
  gone, and `ff status` in the user's own session is unchanged.
- The four pictures are looked at: the window fills the output, the text is in the monospace font, and the dark
  and light pictures use their own themes.

### Verification Script

```bash
set -euo pipefail
bash -n tools/shot.sh
bash tools/shot.sh base keys
test -s target/shots/base-dark.png && test -s target/shots/base-light.png
test -s target/shots/keys-dark.png && test -s target/shots/keys-light.png
if bash tools/shot.sh nosuch; then exit 1; fi
```
