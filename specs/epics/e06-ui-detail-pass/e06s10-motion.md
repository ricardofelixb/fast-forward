# e06s10: Motion that follows Omarchy

## 1. Story

As someone editing a song from the window and the CLI, I can spot a clip changed by another client and notice that I am recording. Both cues respect the desktop animation toggle.

## 2. Type, risk, context

Feature, P2, 3 BCPs. Depends on e06s03 for clip bounds and outline order and e06s07 for the REC cell. Runs beside e06s08. No engine or project-format changes.

Accepted limits: the outline compares the previous and current drawn snapshots, so multiple edits before one draw collapse to the final visible change. Removed clips, observed project replacements, initial load and offscreen clips get no visible outline.
A same-file replacement followed by new revisions before the next draw may look like an edit. An edit racing a window-owned command can be folded into that command's baseline rather than flashing. Recorder commits are treated like other outside edits when they arrive through the session rather than `App::execute`.

## 3. Context and dependents

`AppearancePaths` and `AppearanceWatch` in `crates/ff-ui/src/watch.rs` locate and watch colours, shell font size and fonts. `App::follow_desktop` and `update_appearance` in `crates/ff-ui/src/app.rs` apply replacements and request repaint on change. Omarchy uses presence of `~/.local/state/omarchy/toggles/hypr/no-animations.lua` to disable desktop animations. The installed shell's `Commons/Style.qml` returns a zero transition duration when animations are disabled. Follow the file via the existing watcher, not a Hyprland IPC dependency or polling.

`App::draw` fetches session snapshots around input dispatch. `App::execute` is where the window runs its requests; `SessionHandle::subscribe` already wakes a real window for an external project change. `Clip` implements equality and project tracks are `Arc`-backed. Use those facts to compare only when the published project changes, without a permanent subscription or a scan on playback ticks.

- `crates/ff-ui/tests/watch.rs` covers late paths and renames. Keep the existing `AppearanceWatch::start` return signature; update only the exhaustive enum match in the app and consumers found by search. Keep the fallback on watcher startup failure.
- `crates/ff-ui/tests/{timeline_clips.rs,timeline_cursor.rs,timeline_mouse.rs}` identify selection, cursor and drag outlines. Motion is off in `App::new` until desktop config loads or a test opts in. Draw the edit outline after clip fill but before selection and cursor, with its own stroke colour and width.
- `crates/ff-ui/tests/status_line.rs` locates the REC cell and status groups. Pulse only the colour of the REC text; leave the playhead, record mark and layout unchanged. Extend wakeups without replacing transport or meter scheduling.

Files: `crates/ff-ui/src/{app.rs,watch.rs,transport_bar.rs,timeline/paint.rs,lib.rs}`, `crates/ff-ui/src/motion.rs` (new), `crates/ff-ui/tests/watch.rs`, `crates/ff-ui/tests/motion.rs` (new), `tools/shot/motion.scene` (new), `README.md`. No new packages.

## 5. Requirements

#### ADDED: Live motion preference

`AppearancePaths` locates the toggle and reads it at startup, including when the watcher cannot start. Extend the watcher's parent rearming and `AppearanceChange` to report effective state on late creation, removal or atomic replacement. A bare `App::new` remains motion-off. Setting the preference off clears pending outlines and stops animation repaint requests at once; re-enabling does not replay old edits.

#### ADDED: Outside clip edit cue

Use an optional state in `App` to remember the comparison snapshot and active outline deadlines. Reason for depth: separating snapshot comparison from time-based drawing allows both source-of-edit and disabled-state tests without a live clock. On the first frame or after a window `Open`, seed the baseline without a cue. `Session::open` installs a new `Document` at revision zero (`crates/ff-engine/src/session.rs:435–448`); no document ID is published. For outside opens, seed on a different project snapshot at revision zero, or on a snapshot change accompanied by a path change. A save changing only path/dirty state does not flash. Before a window command, observe pending outside changes; after a successful local edit, advance the baseline to its published snapshot without creating outlines. For external changes compare clip IDs, track IDs and clip values, skipping pointer-identical tracks where safe. A new, moved, resized or otherwise changed clip starts or renews the cue. Remove stale cues for deleted clips. Draw one inside 2 px outline using `cyan` on the visible clip span, including repeats as one span. Hold 400 ms, then fade over 200 ms with ease-out towards the underlying pixels. Offscreen cues expire without scheduling their own redraw.

#### ADDED: Recording cue

Use the existing `REC` label. While recording and motion is on, alternate between `red` and a mix of 75% red with the background. Hold between 200 ms ease-out transitions, one pair of transitions per second. Start at full red. With motion off it is always full red. No outline or pulse repaints beyond the completed fade or after recording stops. Time comes from egui frames, passed as data to the cue computation.

## 17. Acceptance

Extend the watcher test with add/remove and late parent creation under a temp home. Kittest and fixed-time tests cover external clip creation and content change, a window edit with no cue, project replacement with reused clip IDs, no replay when re-enabled, hold/fade/expiry, and no motion-only repaint at rest. Check an outlined selected clip still has its normal selection, and test REC colour with motion on and off. Session integration tests use explicit inputs and frame times, without relying on screenshot timing.

`motion.scene`: add a note track and a four-bar clip from the CLI, add a note, then start recording with transport looping over that clip. Check the dark/light pictures for theme `red` and the track's `blue`. Look at both to check the REC cell holds its position, recording is legible, and the clip frame is intact. The short outside-edit cue and pulse timing are pinned by the fixed-time tests, not a capture deadline.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --locked --test motion --test watch --test timeline_clips --test timeline_cursor --test timeline_mouse --test status_line
bash tools/shot.sh motion
```
