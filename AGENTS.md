# Working on Fast Forward

- CI runs the full `bash tools/check.sh` gate on every pull request. Locally, run only the checks scoped to your changes. Change the gate, not the workflow, when adding a check.
- For any change to how the window looks, add or extend a scene, run `bash tools/shot.sh <scene>` and look at both pictures.
- Never weaken a lint, a rule in `deny.toml`, or a snapshot to make a check pass without explaining why in the pull request.
- Suppress a lint only on the smallest item with `#[expect(lint, reason = "why")]`. Never use `#[allow]`.
- Keep `#![forbid(unsafe_code)]` in every crate root except `crates/ff-clap/src/lib.rs`, which uses `#![deny(unsafe_code)]`. The only `unsafe` code allowed is in `crates/ff-clap`: the `clack-host` call to `PluginEntry::load` to load a plugin library and the call to `PluginGui::set_parent` to embed its editor window. Use a separate `#[expect(unsafe_code, reason = "...")]` for each call. Put a module with children in `name.rs` beside `name/`, not in `name/mod.rs`.
- Do not call `unwrap()` outside a `#[test]` function. Use `expect("why this holds")` only for an invariant.
- Nothing prints except through the output code in `ff-cli`. Keep output deterministic: no clock, no hash-map iteration order, and no absolute paths in snapshots.
- Declare dependency versions as `major.minor` in `[workspace.dependencies]` and inherit them in member crates. Run the `deny` step for each new dependency.
- Open one pull request per story.
- Every user-facing song edit needs a CLI command and guidance in `crates/ff-cli/skill/`; selection, focus and other view-only actions are not song edits. When you add, remove or change a command, parameter or reply, update `references/commands.md` and the affected guides in the same pull request. Exercise new worked examples in `crates/ff-cli/tests/skill.rs` (`cargo nextest run -p ff-cli --locked -E 'test(skill_)'`).
- When adding an editable control, use the shared model and check the CLI route and automation discovery on every applicable owner. If it cannot be automated, test and explain the specific limitation. Check completeness against actual UI controls, block descriptors or a CLAP fixture, not just the command or target list under test.

To accept an intentional CLI change, run `INSTA_UPDATE=always cargo nextest run --workspace --locked`. Review the diff and commit the changed snapshots with the output change. The gate never updates snapshots.

After reading the release notes, bypass the three-day dependency cooldown for one crate with `CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow cargo update <crate> --precise <version>`. Review `Cargo.lock` and run the gate.

## Driving `fast-forward`

- `fast-forward skill` prints the agent skill and `fast-forward skill install` installs it for pi, Codex, Gemini and Claude Code.
- Start with `fast-forward commands --json` for the supported commands, parameters, and examples.
- Use `fast-forward launcher install` to add Fast Forward to the current user's app launcher, or `fast-forward launcher remove` to remove it. Reinstall after moving the binary. Neither command needs a live session.
- Start a live session with `fast-forward serve [FILE]`. In another shell, use `fast-forward state --json` to read the live project. Use `track list --json`, `clip list --json`, or `note list t1 --json` for a narrower view.
- In a live session, `fast-forward undo` and `fast-forward redo` share the last 500 undo steps across clients. Use `fast-forward status --json` to check `dirty` and `fast-forward save [FILE]` to save. `fast-forward open` and `fast-forward quit` refuse to discard edits without `--discard` and `--force`, respectively. Ctrl+C in the server discards unsaved changes.
- Use `fast-forward -p song.ffp` to work directly on disk. You can read the saved file while it is open in a session, but edits to it must go through the session.
- Use IDs for tracks (`t1`), returns (`r1`), clips (`c1`), and notes (`n1`), not names or list positions. Use `fast-forward mixer --json` to read master, track, and return settings and post-fader sends.
- A track holds either note clips or audio clips. Use `fast-forward track add drums --audio` for an audio track. Note commands and `clip add`, `track patch`, and `track arm` refuse audio tracks. Move or copy clips only between tracks of the same kind.
- Use `fast-forward audio import loop.wav --start 8` to import on a new audio track, or add `--track t2` for an existing audio track. Save a new session before importing; files outside the project folder are copied to `audio/` beside it.
- Volume automation belongs to a track at song beats and spans clip repeats. Use `fast-forward automation set`, `remove`, `clear`, or `list --json`. To make a fade, run `fast-forward automation set t1 volume 0 0` and `fast-forward automation set t1 volume 32 -60`. Use `fast-forward automation enable t1 volume off` to hear the base volume without losing points, and `on` to hear the fade again. Use `fast-forward automation move t1 volume 32 --to 24 --value -48` to move a breakpoint, change its value, or do both.
- Use `fast-forward automation targets t1 --json` to discover a track's controls. On a note track with `filter1`, run `fast-forward automation set t1 filter1.cutoff 0 200` and `fast-forward automation set t1 filter1.cutoff 32 8000` to sweep from 200 Hz to 8000 Hz across eight bars of 4/4. Compare `fast-forward measure --track t1 --from 0 --to 4 --json` with `fast-forward measure --track t1 --from 28 --to 32 --json`: a higher `centroid_hz` means a brighter sound. The sweep affects only that track, live and in renders, without editing the patch. If the filter is missing, the lane stays on the track and `fast-forward automation list` marks it unresolved.
- Use `fast-forward clip loop c1 4` to repeat a clip four times. Repeating a note clip does not add stored notes. A note added in a repeat lands at the same position in the first pass.
- Times are in quarter-note beats, tempo in BPM, and track volume in dB. Track pan ranges from -1 (left) to 1 (right), with 0 at centre. Pitch is a note name (`C4`) or a MIDI number (0–127). Velocity is 1–127, default 100.
- For many edits, send JSON lines to `fast-forward batch` live (one undo step) or `fast-forward -p song.ffp batch` on disk (one save). Each line has a `cmd` and an `args` object, e.g. `{"cmd":"note add","args":{"track":"t1","pitch":"C4","start":0,"length":1}}`. Blank lines and `#` comments are skipped. Either every edit succeeds or none is applied.
- Separate `fast-forward -p` invocations don't share undo history.
- Use `fast-forward midi list` to check keyboard connections and `fast-forward midi rescan` after plugging one in. `fast-forward track arm t1` selects the keyboard's note track; the first note track is armed by default.
- Use `fast-forward click on` for the metronome, `fast-forward record` to start a take, and `fast-forward stop` to commit and stop. `fast-forward record` again commits and keeps playing. Each nonempty take or loop pass is one undo step. The click is live only.
- Use `fast-forward patch audition <patch>` in a live session to hear a patch without assigning it. It is not an edit.
- Use `fast-forward serve --no-audio --no-midi` for sessions that must not open devices.

### Measuring changes

- Run `fast-forward measure --json` before and after a live edit (add `-p song.ffp` to measure from disk). Add `--track t1` to measure that track alone, even if muted, or `--return r1` to measure the return fed by audible tracks. Both scopes bypass the master.
- While playing, run `fast-forward meters --json` for current track, return, and master peaks and limiter reduction. Silent levels are `null`; `--no-audio` sessions report `null` for every peak.
- A lower `centroid_hz` means a darker sound. The master limiter is on by default at -1.0 dBTP; `limiter_reduction_db` shows the largest gain reduction. Use `fast-forward master volume -3` to turn down the whole mix or `fast-forward master limiter off` to hear the raw sum. Keep `clipped_samples` at 0.
