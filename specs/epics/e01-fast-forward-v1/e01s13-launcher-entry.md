# e01s13 — Launcher entry

## 1. Story

As a person at the desk, I run `ff launcher install` once and from then on find Fast Forward in the Omarchy app
launcher with its own icon, where Enter opens the window, so that starting the DAW does not need a terminal.

## 2. Type, risk, context

- Type: feature. Risk: P2. BCPs: 3.
- Depends on: e01s10 (the window, `ff open` and the Wayland app id). It runs after e01s12 because the stories go
  one at a time and both touch `README.md` and the command snapshots.
- Shared reference: `specs/epics/e01-fast-forward-v1/architecture.md` §2, and the `omarchy-make-app` skill
  (`/home/ricardo/.pi/agent/skills/omarchy-make-app/templates.md`, section `share/<name>.desktop`) for what an
  Omarchy launcher entry holds.

Accepted limits: the entry is installed for the current user only, by `ff` itself; no PKGBUILD and no omarchy-pkgs
package, so nothing installs the `ff` binary system-wide; the entry points at the `ff` that installed it, so after
moving the binary the person runs `ff launcher install` again; English name and comment only; no MIME type, so a
`.ffp` file does not open Fast Forward from a file manager; one fixed icon that does not follow the theme.

## 3. Context

After e01s10 `ff open` starts the window with the Wayland app id `fast-forward`, and the window can only be
started from a shell. A launcher lists an app when a desktop entry for it exists, and shows the right icon on the
running window when the entry's file name equals the window's app id.

Files touched: new `crates/ff-cli/src/launcher.rs`, new `crates/ff-cli/assets/fast-forward.svg`, new
`crates/ff-cli/tests/launcher.rs`, `crates/ff-cli/src/{main.rs, route.rs}`, `crates/ff-core/src/registry.rs` (two
command specs), `crates/ff-ui/src/{lib.rs, app.rs}` (the app id becomes the public constant `ff_ui::APP_ID`), the
command snapshots under `crates/ff-cli/tests/snapshots/`, `.github/workflows/ci.yml`, `AGENTS.md`, `README.md`.

No new external packages.

Verified details:
- The skill's entry: `[Desktop Entry]`, `Type=Application`, `Name`, `Comment`, `Exec=<name> %f`, `Icon=<name>`,
  `Terminal=false`, `Categories`, `StartupWMClass=<name>`; a user install puts it in
  `~/.local/share/applications/<name>.desktop` with the icon in
  `~/.local/share/icons/hicolor/scalable/apps/<name>.svg`, and that is enough for the app to appear in the Omarchy
  launcher (`Super + Space`). A local entry shadows a package's entry of the same name.
- egui 0.38.0 docs, `ViewportBuilder::with_app_id`: "On Wayland this sets the Application ID for the window" and
  "The `app_id` should match the `.desktop` file distributed with your program."
- This machine: `XDG_DATA_HOME` is unset, `~/.local/share/applications` and
  `~/.local/share/icons/hicolor/scalable/apps` exist, no icon cache file sits in `~/.local/share/icons/hicolor`,
  and `desktop-file-validate` is installed (Arch package `desktop-file-utils`).

## 5. Requirements

#### ADDED: `ff launcher install` and `ff launcher remove` (`ff-cli/src/launcher.rs`)

- Both are in the registry with kind `session`, so `ff commands --json` lists them. They run in the `ff` process
  itself: they need no running app and no `-p`.
- The data directory is `$XDG_DATA_HOME` when it is set to an absolute path, else `~/.local/share`.
- `ff launcher install` writes two files, creating directories as needed, each through a temporary file renamed
  into place:
  - `<data>/applications/fast-forward.desktop`:

    ```ini
    [Desktop Entry]
    Type=Application
    Name=Fast Forward
    Comment=The AI+Human DAW
    Exec=/home/me/.cargo/bin/ff open %f
    TryExec=/home/me/.cargo/bin/ff
    Icon=fast-forward
    Terminal=false
    Categories=AudioVideo;Audio;Midi;Sequencer;
    StartupWMClass=fast-forward
    ```

  - `<data>/icons/hicolor/scalable/apps/fast-forward.svg`, the icon compiled into the binary.
- The path in `Exec` and `TryExec` is `std::env::current_exe()` of the `ff` that runs the command, made canonical.
  In `Exec` it is written bare when it holds only letters, digits and `/ . _ + -`; otherwise it is written in
  double quotes with the escapes the Desktop Entry Specification asks for, and `%` doubled. A path with a line
  break is refused with a one-line error. `TryExec` makes a launcher hide the entry when that binary is gone.
- The file name, `Icon` and `StartupWMClass` all come from `ff_ui::APP_ID` (`fast-forward`), the same constant
  the window passes to `with_app_id`, so the entry and the window cannot drift apart.
- Running it again overwrites both files, which is how the entry follows a moved or rebuilt binary.
- Text output names both files and ends `Fast Forward is in the app launcher.` `--json` prints
  `{"desktop":"…","icon":"…","exec":"…"}`.
- `ff launcher remove` deletes those two files and nothing else. When neither exists it prints
  `No launcher entry is installed.` and exits 0.
- A `ff` built with `--no-default-features` has no window to launch: both commands exit 1 with
  `this ff was built without the window, so there is nothing to launch.`
- At the window's prompt `launcher` is refused with a one-line reason, as `serve` is.
- No `update-desktop-database` call and no icon cache update: the entry declares no MIME type, and the skill's own
  user install does neither.

#### ADDED: Icon (`crates/ff-cli/assets/fast-forward.svg`)

- One square SVG, `viewBox="0 0 64 64"`: a `#FFD60A` square with sharp corners (decision 8; the skill's template
  rounds them) and the fast-forward mark, two right-pointing triangles in `#111111`
  (`14,16 32,32 14,48` and `32,16 50,32 32,48`). These are the fallback palette's accent and background.
- It is embedded with `include_str!`, so the binary carries it and no install step copies files from the source
  tree.

#### MODIFIED: CI packages (`.github/workflows/ci.yml`)

**Before:** (e01s08) the `test` job installs `libpipewire-0.3-dev`, `libclang-dev` and `libasound2-dev`.

**After:** it also installs `desktop-file-utils`, because the launcher test runs `desktop-file-validate`. The test
fails when the tool is missing instead of skipping, so a green run proves the entry is valid. `README.md` lists
the package among what the tests need.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by end-to-end tests in `crates/ff-cli/tests/launcher.rs`, each with `XDG_DATA_HOME` pointing at a
temporary directory, so no test touches the person's own launcher:

- `ff launcher install` exits 0 and both files exist; the desktop entry equals the text above with this test's
  `ff` path in `Exec` and `TryExec`; the icon file's bytes equal the embedded asset.
- `desktop-file-validate` accepts the installed entry with no output.
- With the binary copied to a directory whose name has a space and a `$`, the entry it installs still passes
  `desktop-file-validate`, and `Exec` is quoted.
- Installing twice leaves exactly the two files, with the second run's content.
- `ff launcher remove` deletes both and leaves a third file placed beside them in `applications/` untouched; a
  second `ff launcher remove` prints the nothing-installed line and exits 0.
- With `XDG_DATA_HOME` unset and `HOME` pointing at a temporary directory, the files land under
  `<home>/.local/share`.
- `ff launcher install --json` prints the three paths as valid JSON.
- `ff commands --json` lists `launcher install` and `launcher remove`.
- Built with `--no-default-features`, both commands exit 1 with the message above and write nothing (this case
  runs in the gate's `headless` step).
- A unit test in `ff-ui` finds `APP_ID` equal to `fast-forward` and used by the viewport builder.

Checked by hand on this machine:

- After `target/release/ff launcher install`, `Super + Space` and typing `fast` shows `Fast Forward` with the
  yellow icon; Enter opens the window.
- `hyprctl clients -j | jq -r '.[].class'` lists `fast-forward` for that window.
- After `ff launcher remove` the launcher no longer lists it.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff="$PWD/target/debug/ff"
tmp=$(mktemp -d)
export XDG_DATA_HOME="$tmp/data"
"$ff" launcher install
entry="$XDG_DATA_HOME/applications/fast-forward.desktop"
desktop-file-validate "$entry"
grep -qx "TryExec=$ff" "$entry"
grep -qx 'StartupWMClass=fast-forward' "$entry"
test -s "$XDG_DATA_HOME/icons/hicolor/scalable/apps/fast-forward.svg"
"$ff" commands --json | jq -e '.commands | map(.name) | index("launcher install") != null'
"$ff" launcher remove
test ! -e "$entry"
"$ff" launcher remove | grep -q 'No launcher entry is installed.'
rm -rf "$tmp"
```
