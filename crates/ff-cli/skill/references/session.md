# Work beside a live session

## Find the project

Run `fast-forward status --json` before touching a song. If it says `Fast Forward is not running`, work on the saved file with `-p song.ffp`.

If a session is running, check `project_path`, `revision`, `dirty`, `undo_depth` and `transport`. If `project_path` is your song, drop `-p`. An edit with `-p song.ffp` fails with `song.ffp is open in the running app. Drop -p to edit it live.` A read with `-p` still works, but shows the last saved file, not the live project.

## Start a session

The user runs `fast-forward open song.ffp` to open the window. There is one session per user. Use the running session if it already holds the song. If it holds a different song, don't switch it out on the user. You can work on your own saved song with `-p` instead.

If no session is running, you can start `fast-forward serve song.ffp` in the background to play a draft through the speakers. Use `fast-forward serve --no-audio --no-midi` when you don't want to open any devices. Transport commands such as `fast-forward play` and `fast-forward stop` still work without audio.

`launcher install` needs no session and registers `.ffp` songs. Its JSON includes the `mime` package path. Both launcher commands list missing cache tools in `missing_tools`.

## Check a Komplete Kontrol keyboard

`fast-forward status --json` reports the live session's `controller.state`:

- `disabled`: this session isn't running the controller (for example, `--no-midi`).
- `absent`: no supported keyboard is available.
- `no_access`: the session found the keyboard but can't open its device. Follow `controller.hint`: `Run fast-forward controller setup once.`
- `busy`: another Fast Forward session owns the device.
- `connected`: this session drives the keyboard. Its screen shows the armed note track.

`controller.model` and `controller.verified` identify the model and say whether it has been checked on hardware. They are null when no model is known; `controller.hint` is null unless access is denied. Controller status is separate from MIDI input. Use `fast-forward midi list` to check which ports carry notes.

## Record the user's playing

Use the same live session so the user's playing lands in the project you're editing. You don't need the window to run these commands:

1. `fast-forward midi list` to check that the keyboard is connected.
2. `fast-forward track arm t1` to route the keyboard to note track `t1`. Read the track IDs first and use the intended track.
3. `fast-forward click on` if the user wants a metronome.
4. `fast-forward record` to start the take.
5. `fast-forward stop` to stop and commit the take.

Choose an input with `input select` before recording. Use `count-in on` for four clicks before a take from stop, or `count-in off` to start immediately.

Each nonempty take is one undo step in the shared history.

## Stay in step

After your edit, note the `revision` from `fast-forward status --json`. Before editing again, check it. If it has gone up, someone else changed the project. Read `fast-forward state --json` again and look up the current clip and note IDs before editing. Read state again if `project_path` changed, too.

A live `fast-forward plugin param set t1 Level 0.25` normally changes the instrument on its next audio block, even with the transport stopped. Held notes keep playing. The same applies to CLAP inserts and effects on returns and master: pass the effect ID to change it without resetting its tail.

`fast-forward undo` and `fast-forward redo` share history with the window and other clients. Only undo straight after your own edit, after checking that the song and revision still match what you noted. Otherwise you might undo the user's take or another edit.

## Leave mix edits ready for A/B review

Before the first edit in a multi-edit live mix turn, run `fast-forward ab start 'Tame the drums'`. It bookmarks the current mix as A and selects B for edits. If a comparison is already open, `ab start` resumes B without replacing A. Pass a new title to rename it, or omit the title to keep it. Make the edits on B and stop for the user to listen. Do not keep, discard or save on their behalf unless they ask.

`fast-forward ab switch` toggles A/B during playback (Alt+A in the desktop app). Pass `a` or `b` to select a side. `fast-forward ab status --json` reports `active`, `title`, `side`, `loudness_match` and `match_gain_db`; `status --json` includes an `ab` object with the title, side and matching fields, or null. Reads show the auditioned side. Select B before looking up IDs for edits. Edits made while listening to A switch back to B. Undo and redo stay within B until the comparison closes.

`fast-forward ab match on` (or **Match** in the top bar) adjusts B's live output by up to 12 dB to match A's measured loudness. Measurement runs in the background. B starts at 0 dB unless a matching result is cached. After an edit, B keeps its current trim until the new result arrives. Check `ab status --json` on B for the current `match_gain_db`. A always uses 0 dB.

Match measures an active loop of at least 400 ms, otherwise up to 32 beats from the playhead, or the full song if shorter. Silent or unmeasurable audio uses 0 dB. The trim never changes the mix or a render. Use `ab match off` to disable it, or omit `on`/`off` to toggle it.

`fast-forward ab keep` keeps B as one undo step. `fast-forward ab discard` restores A without adding an undo step. All `ab` commands require a live session and reject `-p`.

## Save without discarding work

`dirty: true` means the project has unsaved changes or an A/B comparison is open. A live CLAP tweak outside a comparison can set `dirty` without changing `revision`. While A/B is open, CLI saves return `ab_open`; choose `ab keep` or `ab discard` first. Saving in the desktop app prompts for **Keep & Save**, **Discard & Save**, or **Cancel**. Run `fast-forward save` to capture the live sound and write it to the project file. If `project_path` is null, save to an explicit path first, for example `fast-forward save song.ffp`. Save a new session before importing audio with `fast-forward audio import loop.wav`.

Never run `fast-forward quit --force` or `fast-forward open other.ffp --discard` unless the user asks to discard their edits. Ctrl+C in the server also discards unsaved work.

## Work on disk

Separate `-p` commands don't share undo history. Copy the `.ffp` before a risky disk edit so you can restore it if needed.

## Worked example: Edit a live song

With no session running, use a scratch folder and create a new `song.ffp`. Start a session on it in one shell:

```sh
fast-forward project new song.ffp
fast-forward serve song.ffp --no-audio --no-midi
```

In another shell, check that `project_path` is the scratch song. Edit without `-p`, read back the live state, and save:

<!-- run: live-edit live -->
```sh
fast-forward status --json
fast-forward tempo set 124
fast-forward track rename t1 Keys
fast-forward state --json
fast-forward save
```

Check status again. The revision should be two higher and `dirty` should be `false`. Read the saved file with `fast-forward -p song.ffp state --json` to confirm it contains the edits. When you're done with the scratch session, run `fast-forward quit`.
