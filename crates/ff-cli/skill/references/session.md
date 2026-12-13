# Work beside a live session

## Find the project

Run `fast-forward status --json` before touching a song. If it says `Fast Forward is not running`, work on the saved file with `-p song.ffp`.

If a session is running, check `project_path`, `revision`, `dirty`, `undo_depth` and `transport`. If `project_path` is your song, drop `-p`. An edit with `-p song.ffp` fails with `song.ffp is open in the running app. Drop -p to edit it live.` A read with `-p` still works, but shows the last saved file, not the live project.

## Start a session

The user runs `fast-forward open song.ffp` to open the window. There is one session per user. Use the running session if it already holds the song. If it holds a different song, don't switch it out on the user. You can work on your own saved song with `-p` instead.

If no session is running, you can start `fast-forward serve song.ffp` in the background to play a draft through the speakers. Use `fast-forward serve --no-audio --no-midi` when you don't want to open any devices. Transport commands such as `fast-forward play` and `fast-forward stop` still work without audio.

Use `fast-forward insert-marker 8` to set where `fast-forward play` starts without moving the playhead. The marker defaults to beat zero and is reported as `transport.insert_marker` in `fast-forward status --json`. Use `fast-forward resume` to continue from the stopped playhead (or after a stopped `seek`). `fast-forward seek 8` moves the playhead immediately without changing the marker. Both `play` and `resume` report playback warnings.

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

## Save without discarding work

`dirty: true` means the project or a live CLAP plugin has unsaved changes. A plugin tweak can set `dirty` without changing `revision`. Run `fast-forward save` to capture the live sound and write it to the project file. If `project_path` is null, save to an explicit path first, for example `fast-forward save song.ffp`. Save a new session before importing audio with `fast-forward audio import loop.wav`.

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
