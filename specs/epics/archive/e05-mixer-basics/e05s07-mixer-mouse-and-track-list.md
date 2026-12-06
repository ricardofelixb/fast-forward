# e05s07 — Mixer mouse control and solo and pan in the track list

## 1. Story

As a musician, I drag a fader, a pan or a send in the mixer, click `M` or `S`, and double-click to reset, and in
the track list I see each track's solo and pan and press `S`, `[` and `]` on the chosen track, so that the mouse
and the arrangement reach the same mixer settings as the keyboard and the CLI.

## 2. Type, risk, context

- Type: feature. Risk: P2. BCPs: 5.
- Depends on: e05s06.
- Shared reference: `specs/epics/e05-mixer-basics/architecture.md` §5.

Accepted limits: a drag previews locally and commits on release, so other clients see the value only after the
release; there is no fine-drag modifier; the track list shows no meters (the mixer does).

## 3. Context

After e05s06 the mixer is drawn by `crates/ff-ui/src/mixer_view.rs` and driven by keys. The timeline already
handles mouse drags that preview locally and commit one command on release (`crates/ff-ui/src/timeline.rs` and
its tests in `crates/ff-ui/tests/timeline_mouse.rs`); this story follows that pattern. The track list
(`crates/ff-ui/src/track_list.rs`) draws one row per track as
`"{mark} {id} {name}  [{patch}]  {:+.1} dB {mute}"`, and its keys live in `TRACK_KEYS` in
`crates/ff-ui/src/keys.rs` (`M` mute, `-`/`=` volume through `Action::Volume`).

Purpose and contract: mouse input and the track list are other ways to issue the same registry commands as the
mixer keys. Contract: every gesture ends in exactly one command, one undo step; an abandoned drag (Esc) sends
nothing.

Files touched: `crates/ff-ui/src/{mixer_view.rs, track_list.rs, keys.rs, app.rs}`, new tests, `README.md`.

No new external packages.

### Dependents

- `TRACK_KEYS`, `Action` and `shortcut_commands()` in `crates/ff-ui/src/keys.rs:211–265, 380–400`, and the
  help overlay.
- The track list row text read by `crates/ff-ui/tests/{shell.rs, timeline.rs}` (labels found by text).
- Esc handling in `crates/ff-ui/src/app.rs` (`Action::Escape`, drag cancel order: roll, drawer, now mixer drag).

## 5. Requirements

#### ADDED: Mixer mouse control

- Drag a volume fader or a send vertically: 1 dB per 4 px, clamped to the range; drag pan horizontally: 0.01 per
  px. While dragging the strip shows the preview value; on release one command (`track volume`, `return volume`,
  `master volume`, `send set`, `track pan`, `return pan`) is sent. Esc during a drag cancels it.
- Click `M` or `S` toggles (`track mute`, `return mute`, `track solo`); click `LIM` toggles `master limiter`.
- Double-click a fader, pan or send resets it (0 dB, centre, `send remove`); the wheel over a control steps it
  like `-`/`=`, one command per notch.
- Clicking a strip chooses it and gives the mixer focus (a track strip also arms the track).

#### MODIFIED: Track list

**Before:** a row shows mark, ID, name, patch, volume and `M` when muted; `TRACK_KEYS` has no solo or pan.

**After:** a row also shows the pan (`C`, `30L`) after the volume and `S` when soloed, and a track that is not
audible is dimmed. In track focus `S` runs `track solo`, `[` and `]` run `track pan` by -0.1 and +0.1 (clamped),
listed in the help overlay and in `shortcut_commands()`.

#### MODIFIED: Documents

**Before:** the README's window section lists the mixer keys.

**After:** it adds the mouse gestures and the track list keys `S`, `[`, `]`.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked by tests in `crates/ff-ui/tests/mixer_mouse.rs` (new), using the kittest fixture:

- Dragging `t1`'s fader down 40 px and releasing sets -10.0 dB in one undo step; the session sees no command
  before the release.
- Dragging pan right 30 px sets 0.30; Esc during a drag leaves the value and the undo depth unchanged.
- Clicking `S` on `t2` solos it; clicking `M` on `r1` mutes it; clicking `LIM` turns the limiter off.
- Double-clicking a send removes it; double-clicking a fader resets to 0 dB; one wheel notch over a fader raises
  it by 1 dB.

Checked by tests in `crates/ff-ui/tests/track_list_mixer.rs` (new):

- A row shows `30L` and `S` after `track pan t1 -0.3` and `track solo t1`; an inaudible track is dimmed.
- In track focus `S` toggles solo, `]` pans +0.1, `[` at -1.0 stays at -1.0; each is one undo step, and the
  commands appear in `shortcut_commands()`.

Checked in `crates/ff-ui/tests/shell.rs`: the help overlay lists the new track keys and the mixer gestures do not
change the existing timeline mouse tests' results.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo test -p ff-ui --test mixer_mouse --test track_list_mixer --test shell
cargo test -p ff-ui --test timeline_mouse --test mixer_keys
```
