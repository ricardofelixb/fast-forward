# e01s10 — A keyboard-first window that follows the Omarchy theme

## 1. Story

As a person at the desk, I run `ff open song.ffp` and get a flat, sharp-cornered, monospace window that wears my
Omarchy theme and changes with it at once. I see the transport and the tracks, drive them from the keyboard, and
watch the agent's edits appear as they happen. Anything the CLI can do, I can type at the window's `:` prompt.

## 2. Type, risk, context

- Type: feature with a new UI surface. Risk: P0. BCPs: 8.
- Depends on: e01s09.
- Shared reference: `specs/epics/e01-fast-forward-v1/architecture.md` §1, §2, §3 (GUI toolkit) and §5.

Accepted limits: English only (Omarchy's language following is deferred); corners are always sharp, so
Hyprland's `decoration:rounding` is not followed; the centre of the window stays empty until e01s11; no mouse
menus and no settings screen; no launcher entry until e01s13, and no package; one window; the font comes from `fc-match monospace`,
so a font fontconfig cannot resolve to a TTF or OTF file falls back to egui's built-in monospace.

## 3. Context

After e01s09 the whole DAW works from the shell with `ff serve`. This story adds the fifth crate, `crates/ff-ui`,
and makes `ff open` start the session with a window. The window holds no project state of its own: every frame
draws `SessionHandle::snapshot()` and `status()`, and every action calls `SessionHandle::execute` with a command
from the registry.

Files touched: new `crates/ff-ui/src/{lib.rs, app.rs, theme.rs, watch.rs, font.rs, keys.rs, transport_bar.rs,
track_list.rs, prompt.rs}`, `crates/ff-cli/src/{main.rs, route.rs}` (`ff open`, the `ui` feature, the prompt's
parser), `crates/ff-core/src/registry.rs` (session command `open` gains its app-starting form), `Cargo.toml`,
`Cargo.lock`, `deny.toml`, `tools/check.sh`, `.github/workflows/ci.yml`, `README.md`.

External packages (slopcheck): eframe 0.38.0 [OK] with features `wgpu`, `wayland`, `x11`, `default_fonts`,
`accesskit`; egui 0.38.0 [OK]; notify 9.0.0 [OK]; toml 1.2.3 [OK]; egui_kittest 0.38.0 [OK] (tests only).

Verified details:
- egui 0.38.0 `Visuals` fields: `dark_mode`, `panel_fill`, `window_fill`, `window_stroke`, `extreme_bg_color`,
  `faint_bg_color`, `override_text_color`, `selection`, `widgets`, `error_fg_color`, `warn_fg_color`,
  `window_corner_radius`, `menu_corner_radius`, `window_shadow`, `popup_shadow`.
- notify 9.0.0: `notify::recommended_watcher(tx)`, `watcher.watch(path, RecursiveMode::NonRecursive)`. Its docs:
  "With inotify, a watch follows the file's inode, so replacing the file can stop notifications for subsequent
  saves. To observe subsequent saves after a file is replaced, watch its parent directory with
  `RecursiveMode::NonRecursive` and filter events whose `Event::paths` contain the target file's path."
- The `eframe::App` trait and the `egui_kittest::Harness` calls were not read line by line during planning. Read
  their 0.38.0 docs before writing `app.rs` and the tests.
- This machine: `~/.local/state/omarchy/current/theme/colors.toml` has `mode = "dark"` and the keys `accent`,
  `selection`, `muted`, `background`, `dark_background`, `darker_background`, `lighter_background`, `foreground`,
  `dark_foreground`, `light_foreground`, `bright_foreground`, `red`, `yellow`, `orange`, `green`, `cyan`, `blue`,
  `magenta`, `brown` and `bright_*` variants. `~/.config/omarchy/shell.toml` has `[font] base-size = 12`.
  `fc-match monospace -f '%{file}'` prints `/usr/share/fonts/Adwaita/AdwaitaMono-Regular.ttf`.
- Omarchy rules taken from the `omarchy-make-app` skill: read the whole palette, support light themes, text on the
  accent picks its own readable colour, colours are written "quoted, bare, or with a trailing comment", "a theme
  switch replaces files and symlinks, so the watcher re-arms on every change, and watching the nearest existing
  ancestor means installing Omarchy later works without a restart", fall back to "a dark palette with `#FFD60A`",
  "React to events, never poll", "Never change Omarchy's config", and text size follows `[font] base-size`.

## 5. Requirements

#### MODIFIED: `ff open`

**Before:** (e01s07) `ff open [file] [--discard]` asks the running app to open a project and fails with the
not-running hint when no app runs.

**After:** with no app running, `ff open [file]` starts the session and the window in the foreground, with
audio and MIDI as `ff serve` does (`--buffer`, `--no-audio`, `--no-midi` apply). With an app running and a file,
the running app opens it as before. With an app running and no file it prints
`Fast Forward is already running (pid N).` and exits 0.

- A `ff` built with `--no-default-features` has no window: `ff open` with no app running fails with
  `this ff was built without the window. Use ff serve.`
- Closing the window ends the app the way `ff quit` does.

#### ADDED: Theme (`ff-ui/src/theme.rs`)

- `Palette::parse(text: &str) -> Palette` reads `colors.toml`. A colour may be quoted, bare or followed by a
  comment, as `#rgb` or `#rrggbb`. A missing or unreadable key takes the fallback palette's value for that key.
  `mode = "light"` makes a light palette.
- Fallback palette, used whole when there is no file: mode dark, background `#111111`, dark_background `#0b0b0b`,
  darker_background `#060606`, lighter_background `#1f1f1f`, foreground `#e6e6e6`, dark_foreground `#8a8a8a`,
  muted `#4a4a4a`, selection `#333333`, accent `#FFD60A`, red `#ff5f57`, yellow `#FFD60A`, green `#5fd787`,
  blue `#5fafff`.
- `Palette::visuals(&self) -> egui::Visuals` maps: background to panels and windows, darker_background to text
  fields, lighter_background to hovered rows and buttons, selection to the selected row, accent to the focus
  outline and the playhead, foreground to text, dark_foreground to secondary text, muted to lines and borders,
  red to errors and the record mark, yellow to warnings, green to the play mark.
- Text and marks drawn on the accent use black or white, whichever has the higher contrast ratio with it.
- Every corner radius is 0 and every shadow is off, for windows, menus, popups, buttons, text fields, selections
  and scroll bars. Panels are flat fills separated by 1 px lines. No colour in `ff-ui` is a literal outside the
  fallback palette.

#### ADDED: Font and text size (`ff-ui/src/font.rs`)

- The font file is what `fc-match monospace -f '%{file}'` prints, asked once at start and again when
  `~/.config/fontconfig/fonts.conf` changes. Every text style uses it. When the command is missing, the file is
  not TTF or OTF, or the font fails to load, the window uses egui's built-in monospace and does not crash.
- The text size is `[font] base-size` from `~/.config/omarchy/shell.toml`, 12 when the file or key is missing,
  kept between 8 and 32. Row heights and the bar heights derive from it.

#### ADDED: Watching (`ff-ui/src/watch.rs`)

- One `notify` watcher thread follows `colors.toml`, `shell.toml` and `fonts.conf`. For each it watches the
  parent directory non-recursively, and for the theme also `~/.local/state/omarchy/current/`, since a theme
  switch replaces the `theme` directory. After every event it re-arms its watches.
- A path that does not exist is followed by watching its nearest existing ancestor, so a theme installed later
  is picked up without a restart.
- On an event the file is read again. A file that is missing or half-written keeps the current palette. A change
  is applied on the next frame and the watcher asks for a repaint with `egui::Context::request_repaint`.
- No timer reads any of these files. Nothing under `~/.config/omarchy` or `~/.local/state/omarchy` is written.

#### ADDED: Window (`ff-ui/src/app.rs`)

- `ff_ui::run(handle: SessionHandle, options: UiOptions) -> Result<()>`. `UiOptions` carries `parse_line`, a
  function from a prompt line to a request, supplied by `ff-cli` from the same registry-built parser the shell
  uses, so the prompt and the shell cannot drift apart.
- Wayland app id `fast-forward`; title `Fast Forward — <project name>`, with `*` when there are unsaved changes.
- Layout, top to bottom: the transport bar (one row), the body (track list on the left at a fixed width in
  characters, the centre empty), the status line (one row), which turns into the prompt.
- Transport bar: play or stop mark, record mark while recording, position as `bar.beat` and in beats, tempo,
  loop range when the loop is on, click state, armed track.
- Track list: one row per track with id, name, patch, volume in dB, `M` when muted, a mark on the armed track.
  The selected row is highlighted. Selecting a track arms it (`track arm`).
- Status line: the last command's one-line result or its error in the error colour, the revision, and
  `? for keys`.
- The window repaints when the session's `subscribe` callback fires, on input, on a watcher event, and once per
  display frame while the transport runs. It does not repaint on a timer while idle.

#### ADDED: Keys and the prompt (`ff-ui/src/keys.rs`, `prompt.rs`)

- `keys.rs` holds one table: key, label, and the registry command it sends. Every entry's command name exists in
  the registry; a test checks it. The `?` overlay is drawn from this table.

| Key | Sends |
| --- | --- |
| Space | `play`, or `stop` while playing |
| R | `record` |
| L | `loop on` or `loop off` |
| C | `click on` or `click off` |
| Home | `seek 0` |
| J / Down, K / Up | select the next or previous track (`track arm`) |
| A | `track add` |
| Delete | `track remove` on the selected track |
| M | `track mute` on the selected track |
| - and = | `track volume`, 1 dB down or up |
| N | prompt filled with `track rename <t> ` |
| T | prompt filled with `tempo set ` |
| Ctrl+Z, Ctrl+Shift+Z | `undo`, `redo` |
| Ctrl+S | `save`; with no file yet, prompt filled with `save ` |
| : | open the prompt |
| ? | show or hide the key overlay |
| Esc | close the prompt or the overlay |
| Q | `quit`; with unsaved changes the status line asks `unsaved changes: s save, d discard, Esc cancel` |

- The prompt takes one line in the shell's syntax without the leading `ff` (`note add t1 C4 0 1 --vel 90`).
  Enter runs it through `parse_line` and `SessionHandle::execute`. Up and Down walk the prompt's history of this
  run. A parse or command error shows in the status line and keeps the line for editing.
- Output of more than one line (`commands`, `state`, `note list`, `blocks`) opens in a scrolling overlay that Esc
  closes.
- `-p`, `serve` and `batch` are refused at the prompt with a one-line reason.
- Single-key shortcuts are off while the prompt has focus.
- Every command in the registry is reachable from the window: by a key or by the prompt.

#### MODIFIED: The gate, CI and dependency rules (`tools/check.sh`, `.github/workflows/ci.yml`, `deny.toml`)

**Before:** (e01s09) the gate has eight steps and builds `ff` one way. `deny.toml` skips four duplicate versions
and has no licence exception.

**After:**

- `tools/check.sh` gains a ninth step, `headless`, after `test`: `cargo clippy -p ff-cli --no-default-features
  --all-targets --locked -- -D warnings`, then `cargo nextest run -p ff-cli --no-default-features --locked`. The
  build without the window is a supported way to run `ff` (servers, CI, agents), so it is linted and tested on
  every pull request. The `test` job's step list in the workflow gains `headless`.
- `deny.toml` gains `skip` entries, each with a `reason`, for the duplicate versions the window's tree brings. The
  planning probe saw eight more: `hashbrown` 0.16.1 (`gpu-allocator`), `itertools` 0.13.0 (`bindgen`),
  `linux-raw-sys` 0.4.15 and `rustix` 0.38.44 (`calloop`, `smithay-client-toolkit`, `winit`), `miniz_oxide` 0.8.9
  (`png`), `rustc-hash` 1.1.0 (`naga`), `thiserror` and `thiserror-impl` 1.0.69 (`calloop`,
  `smithay-client-toolkit`). The entries follow what `cargo deny check bans` reports on this story's lockfile.
- `deny.toml` gains one `[[licenses.exceptions]]` entry: crate `epaint_default_fonts`, allowing `OFL-1.1` and
  `Ubuntu-font-1.0`. That crate embeds egui's fallback fonts; the two licences cover font files, not code, and
  are allowed for this crate only.
- When the lockfile cannot resolve because a needed release is younger than the three-day cooldown, the one
  command is `CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow cargo update <crate> --precise <version>`, and the
  pull request says which crate and why. Seen while planning: `pin-project-lite` 0.2.19 (needed by `tracing` under
  `winit`), whose older 0.2 releases were yanked for a soundness fix.
- When the window crate's build on the `ubuntu-26.04` runner asks for a system library, its package joins the
  `test` job's install line and `README.md`. The planning probe resolved this tree and checked it with cargo-deny;
  it did not build it on that runner image.
- Every test of this story passes with no display: the window tests use `egui_kittest`, and no test opens a
  window.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests (`ff-ui` unit tests and `egui_kittest`, no display needed):

- `Palette::parse` of this machine's `colors.toml` content gives accent `#7daea3`, background `#282828`,
  foreground `#d4be98`. `accent = #7daea3`, `accent = "#7daea3"` and `accent = "#7daea3" # teal` all parse.
  A file with only `accent` gives the fallback for every other key. `mode = "light"` gives light visuals.
- With no file, the palette is the fallback and its accent is `#FFD60A`.
- Text on accent `#FFD60A` is black; on accent `#1e3a8a` it is white.
- In the visuals of any palette, every corner radius is zero and every shadow has no size.
- Watcher, in a temporary directory: rewriting `colors.toml` in place, replacing it by rename, and replacing its
  parent directory each deliver a new palette within one second; creating the directory and the file after the
  watcher started delivers the palette; a half-written file delivers nothing and the old palette stays.
- `base-size = 16` in a temporary `shell.toml` gives text size 16; a missing file gives 12; `base-size = 200`
  gives 32.
- A font path that is not a font file leaves the built-in monospace in use.
- Every command name in the key table exists in the registry.
- With a session of two tracks in the harness: both rows show; pressing Down selects `t2` and `status().armed` is
  `t2`; pressing M mutes it in the snapshot and one `undo` unmutes it; pressing Space sets `playing`.
- A `track add` executed through a second `SessionHandle` clone shows as a third row on the next frame.
- Typing `:`, `tempo set 90`, Enter sets the tempo to 90 as one undo step; `tempo set 9000` shows the error and
  keeps the line; `-p x.ffp state` is refused.
- With unsaved changes, Q shows the question and does not quit; `d` quits.

Checked through the binary:

- `ff open` built with `--no-default-features` exits 1 with the message above.
- With `ff serve` running, `ff open` prints the already-running line and exits 0.

Checked by hand on this machine:

- `omarchy agent look app --out /tmp/ff-dark.png -- target/debug/ff open --no-audio --no-midi` and the same with
  `--theme catppuccin-latte`: read both images. The window wears the theme's colours in dark and in light, text
  is readable on every surface, nothing is rounded, the font is the desktop's monospace.
- With the window open, `omarchy theme set <another theme>` recolours it at once, and
  `omarchy display text size` changes its text size at once.
- `ff note add`, `ff track add` and `ff undo` from a shell show in the window as they run.
- With the window idle and the transport stopped, `top` shows the process at about 0 % CPU.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --no-default-features --locked
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp/run"
mkdir -p "$XDG_RUNTIME_DIR"
! target/debug/ff open
cargo build -p ff-cli --locked
ff="$PWD/target/debug/ff"
"$ff" serve --no-audio --no-midi > "$tmp/serve.log" &
until grep -q '^listening' "$tmp/serve.log"; do sleep 0.1; done
"$ff" open | grep -q 'already running'
"$ff" quit --force
wait
rm -rf "$tmp"
# No timer reads the theme: the watcher is the only reader besides start-up.
! grep -rnE 'sleep|interval|request_repaint_after' crates/ff-ui/src/watch.rs crates/ff-ui/src/theme.rs crates/ff-ui/src/font.rs
```
