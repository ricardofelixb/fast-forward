# e05s06 — A keyboard-first mixer in the drawer

## 1. Story

As a musician at the keyboard, I press `X` to open the mixer under the arrangement, move across the strips with
the arrows, turn a track down with `-`, solo it with `S`, raise its reverb send, and watch every strip's meter
and the master meter move while the song plays, so that I mix without leaving the keyboard or the window.

## 2. Type, risk, context

- Type: feature. Risk: P1. BCPs: 8.
- Depends on: e05s05 (meters through `SessionHandle::meters()`).
- Shared reference: `specs/epics/e05-mixer-basics/architecture.md` §5, §4.1, §6.

Accepted limits: no mouse control yet (e05s07); return effects are edited with `return effect …` commands from the
`:` prompt, not in a panel; strips have a fixed width and scroll horizontally when they do not fit; the mixer
shows peak meters only.

## 3. Context

The window (`crates/ff-ui/src/app.rs`, `App`) lays out the transport bar on top, the status line at the bottom,
the patch panel on the right (`I`), the bottom drawer (`crates/ff-ui/src/drawer.rs`, `Drawer`, resized with
Alt+Up/Down and its height saved) holding the piano roll, and the arrangement (track list and timeline) in the
centre. `Focus { Tracks, Timeline, Roll, Patch }` decides which keys apply; Tab cycles it. Keys live in tables in
`crates/ff-ui/src/keys.rs` (`KEYS`, `TRACK_KEYS`, `TIMELINE_KEYS`, …), each row naming its help text and the
registry command it runs; `keys::shortcut_commands()` lists those commands and a test checks each exists in the
registry. Every window action runs a registry command through `SessionHandle::execute`, so undo and the socket see
it.

Purpose and contract of the new view: show the `mixer` query's data (architecture.md §4.1, read from the
snapshot, not re-queried) and the meter bank, and change it only through commands. Contract: the arrangement,
roll, patch panel and their keys behave as before when the mixer is closed.

Files touched: `crates/ff-ui/src/{app.rs, drawer.rs, keys.rs, mixer_view.rs (new), transport_bar.rs, lib.rs}`,
new tests, `README.md` (window keys).

No new external packages.

### Dependents

- `Drawer` users in `crates/ff-ui/src/app.rs` (open, height, the roll's draw and focus paths at
  `app.rs:301–345, 424–453, 618–660`) and the drawer tests in `crates/ff-ui/tests/{shell.rs, piano_roll.rs,
  piano_roll_view.rs}`.
- The Tab cycle in `app.rs:641–660` gains `Focus::Mixer`.
- `keys::shortcut_commands()` and its registry test; the help overlay lists the new rows.
- If e04 adds a drawer view, it becomes another `DrawerContent` variant (architecture.md §6).

## 5. Requirements

#### ADDED: Drawer content

- `Drawer` holds `content: DrawerContent { Roll, Mixer }`. `X` (global, not while typing in the prompt) opens the
  drawer on the mixer, or closes it when the mixer is showing; when the roll is showing, `X` switches to the
  mixer. Opening the roll (Enter on a clip) switches the content to the roll. Esc in `Focus::Mixer` closes the
  drawer and returns focus to the track list.

#### ADDED: Mixer view (`crates/ff-ui/src/mixer_view.rs`)

- Strips as architecture.md §5: tracks in project order, returns, master pinned right; a strip is 12 characters
  wide in the theme's monospace font and shows ID and name (truncated), a two-channel vertical meter coloured
  green below -12 dBFS, yellow to -3, red above, with the peak in dB (`-inf` when silent), volume in dB, pan (`C`,
  `30L`), `M` and `S` (lit when on; a muted track that is not audible is drawn dimmed, a soloed track lit even
  when muted), and one row per return with the send level or `–`.
- The master strip shows its volume, `LIM` lit when the limiter is on, and the gain reduction in dB when below
  -0.1 dB.
- The chosen strip and control are outlined with the focus outline used by the track list when `Focus::Mixer`.
- Colours come from the `Palette`, so the Omarchy theme applies.

#### ADDED: Mixer keys (`Focus::Mixer`)

- Left/Right choose a strip; choosing a track strip runs `track arm` (as J/K does), returns and master are chosen
  locally. Up/Down choose the control: volume, pan, then each send row.
- `-`/`=` step the chosen control: volume or send ±1 dB (`track volume`, `return volume`, `master volume`,
  `send set`), pan ±0.1 (`track pan`, `return pan`). `=` on an empty send row adds it at -12 dB.
- `0` resets: volume to 0 dB, pan to centre, a send row to `send remove`.
- `M` mutes the chosen track or return (`track mute`, `return mute`); `S` solos the chosen track (`track solo`);
  `Shift+L` on the master strip toggles the limiter (`master limiter`), since plain `L` stays the global loop
  key; `M` and `S` do nothing on the master. `A` adds a return with a reverb (`return add --effect reverb`).
- Each key is one command, one undo step; a refused command shows its error in the status line as other keys do.
- Key repeat applies to `-`/`=` and the arrows only.

#### MODIFIED: Transport bar

**Before:** play state, position, tempo, loop, click and armed track.

**After:** also a compact horizontal master meter (two thin bars) and, when the limiter reduces, `LIM -2.4`.

#### MODIFIED: Documents

**Before:** the README's window section lists the arrangement, roll and patch panel keys.

**After:** it adds `X` and the mixer keys.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-ui/tests/mixer_view.rs` (new), using the kittest window fixture with a device-free
session:

- `X` opens the drawer on the mixer; strips for `t1`, `t2`, `r1` and `master` are found by their labels; `X`
  again closes it; with the roll open, `X` switches to the mixer and Enter on a clip switches back.
- A muted track shows `M` lit and its strip dimmed; soloing it lights `S` and undims it; a send row shows
  `r1 -12.0` and `–` for a track without a send; the master strip shows `LIM`.
- Meter drawing is driven by a stubbed `MeterReading` (a test-only constructor), so a -6 dBFS level and a silent
  strip (`-inf`) render deterministically.

Checked by tests in `crates/ff-ui/tests/mixer_keys.rs` (new):

- In `Focus::Mixer`, Right then `-` lowers `t2` by 1 dB (`ff state` shows -1.0) and arms `t2`; Ctrl+Z restores
  it.
- Down to pan, `=` twice pans right by 0.2; `0` centres it.
- Down to the `r1` send row, `=` on an empty row adds a send at -12 dB; `0` removes it.
- `M` and `S` on a track strip toggle mute and solo; `M` on a return toggles its mute; `Shift+L` on the master
  toggles the limiter; `A` adds `r2` with a reverb.
- Every new key row's command appears in `keys::shortcut_commands()` (the registry test passes).

Checked in `crates/ff-ui/tests/shell.rs`: Tab reaches `Focus::Mixer` only while the mixer is open, and the
existing focus cycle is unchanged when it is closed; the transport bar shows the master meter.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo test -p ff-ui --test mixer_view --test mixer_keys --test shell
cargo test -p ff-ui --test timeline_keys --test piano_roll --test patch_panel
```
