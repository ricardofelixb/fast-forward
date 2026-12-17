# Fast Forward

Fast Forward is a digital audio workstation for people and AI agents, written in Rust.
Play and edit in a window while agents work on the same project through `fast-forward`.
`fast-forward` also runs headless: it can edit tracks, notes, tempo, and loops, and render a WAV without a display or sound card.

## Setup

On Linux x86_64, install [rustup](https://rustup.rs/) and [mise](https://mise.jdx.dev/), then run:

```bash
rustup toolchain install
mise install
```

Rustup reads `rust-toolchain.toml`. Mise reads `mise.toml` and `mise.lock`.
If you do not use mise, install the four versions listed in `mise.toml` and put them on your `PATH`.

The Linux build needs `libpipewire-0.3-dev`, `libclang-dev`, and `libasound2-dev` on Debian and Ubuntu,
or `pipewire`, `clang`, and `alsa-lib` on Arch. The launcher tests also need `desktop-file-utils`.

Install from the checkout:

```bash
cargo install --locked --path crates/ff-cli
```

Cargo installs both `fast-forward` and `ff` in its bin directory. Use `fast-forward` in new commands:
Omarchy's Bash aliases `ff` to `fzf`. Existing scripts can still call the `ff` executable.
To run from the checkout without installing, use `cargo run --locked -p ff-cli -- <args>`.

## Local audio generation

`fast-forward generate` makes stereo parts at 44.1 kHz with Stable Audio 3 Medium.
The first generation downloads about 4.76 GB of official model files. Fast Forward checks their
SHA-256 hashes and stores a converted SAME-L decoder alongside them, about 1.19 GB extra.
By default, models go in `$XDG_CACHE_HOME/fast-forward/models` or `~/.cache/fast-forward/models`.
Run `fast-forward generate models-dir /models/audio` with an existing directory to store models
there instead. Run `fast-forward generate models-dir` to check the active path, or add `--reset`
to restore the default. Changing this setting does not move or delete existing files. ONNX Runtime
still uses the `runtimes` subdirectory of the Fast Forward cache.

The model uses the [Stability AI Community License](crates/ff-generate-assets/vendor/license.md).
It is free for research and noncommercial use. Commercial use under US$1 million in annual revenue
requires registration with Stability AI. The [Gemma terms](crates/ff-generate-assets/vendor/license-gemma.md)
also apply to the text encoder. Fast Forward prints the terms and download progress on stderr.

On Linux x86-64, Fast Forward also downloads and verifies ONNX Runtime 1.32.0. With no visible
NVIDIA driver it downloads the 13.4 MB CPU build. With a visible driver it downloads the CUDA 13
build, CUDA runtime, cuBLAS, cuRAND, and cuDNN, 1.08 GB total. If CUDA setup fails, the GPU build
runs generation on CPU. No Python, CUDA toolkit, or separate ONNX Runtime install is needed.
`ORT_DYLIB_PATH` remains an optional override.

The runtime uses the [ONNX Runtime MIT license](crates/ff-generate-assets/vendor/license-onnxruntime.txt)
and the [NVIDIA CUDA Toolkit](https://docs.nvidia.com/cuda/archive/13.0.2/eula/index.html) and
[cuDNN](https://docs.nvidia.com/cudnn/reference/eula/) licenses.
Fast Forward keeps the exact licenses and third-party notices alongside the cached libraries.

## Render a chord

```bash
fast-forward project new song.ffp
fast-forward -p song.ffp tempo set 100
fast-forward -p song.ffp note add t1 C4 0 1
fast-forward -p song.ffp note add t1 E4 0 1 --vel 90
fast-forward -p song.ffp note add t1 G4 0 1
fast-forward -p song.ffp state --json
fast-forward -p song.ffp render out.wav
```

Note times are in beats. Pitches can be note names such as `C4` and `Bb2`, or MIDI numbers from 0 to 127.
The built-in saw synth renders 48 kHz stereo float WAV. `render out.wav --tail 1` keeps exactly one second
after the last note instead of stopping when the envelope finishes.

## Open the window

Run `fast-forward open song.ffp` to open a project, or `fast-forward open` with no session running to start a new untitled
project. New projects start with an armed MIDI track (`t1`, using the `init` preset) and an empty
audio track (`t2`). Plug in a MIDI keyboard and play without starting transport or recording. These
tracks are part of the initial project, so you can close an untouched window without a save prompt.
Opening a saved project keeps its existing tracks, even if it has none.

On Omarchy the window follows live theme, text size, and monospace font changes. The arrangement shows each track's clips next to the
track list, with a bar ruler, the song loop, and the playhead. Each track has a colour from the theme,
shown on its clips, its header stripe, and its mixer strip. A clip shows its title in a padded strip,
with its notes or waveform below. Repeats keep the same preview in dimmer colours, without the title.

Each track header has two lines: arm mark, ID, name, mute (`M`), and solo (`S`) above; instrument,
volume, and pan below. The columns line up across tracks, and long names and instruments end in `…`.
An unnamed track shows its ID once. Click `M` or `S` to run `track mute <id>` or `track solo <id>`
without arming the track. Each click is one undo step. Click elsewhere in the header to arm the track.

As you zoom out, bar numbers and grid lines thin out in steps of four. Strong grid lines mark bars
1, 5, 9 and so on when visible. The space below the last track has no grid. The playhead uses the
accent colour when stopped, green when playing, and red when recording.

The list and timeline show as many tracks as fit. Scroll them together to see more tracks without
changing which one is armed. The arrangement brings the armed track into view when you arm a
different track or resize the window.
The timeline bar cursor outlines one bar on the armed track. If the bar starts inside a clip, the clip
is outlined and named above the track list, including its repeat count if looped. The view does not
follow playback. The arrangement fills the window at startup. Press Enter on a clip or double-click
it to open the piano roll drawer below the arrangement. Enter on an empty bar creates a one-bar clip
and opens it; press Enter again to add a note. The roll shows the first pass of a looped clip and dims
beats outside the clip's window.

Press Esc in the roll to close it and return to the same clip in the timeline. If you're dragging,
Esc cancels the drag first. Drag the drawer's top edge or press Alt+Up / Alt+Down to resize it. Fast
Forward remembers the height, but always starts with the drawer closed.
Edits from another `fast-forward` client appear as they land. New or changed clips in view flash a cyan outline.
MIDI notes appear when the take or loop pass ends. The `REC` label pulses while recording. Both cues
follow Omarchy's animation toggle: with animations off, clips don't flash and `REC` stays red.

The top line shows playback and recording, four beat lamps, bar and beat, total beats, and tempo.
Next come loop, click, and the armed track, then the project name. A `*` marks unsaved edits. Missing
audio and limiter reduction appear beside the master meter at the right. As the window narrows, the
project name drops first, then loop, click, and arm, then total beats. Use `fast-forward status` and `fast-forward meters`
for the full readouts.

Press `Ctrl+,` to open Settings. **Output buffer** shows the granted size and its duration at the
current sample rate. Choose a size to reopen the output without closing the project. If the device
refuses, Settings shows why and keeps the old stream. Choose a microphone and a track input channel,
check the input peak, or see whether Hum to MIDI is listening. Expand **Details** for the audio host,
device, sample rate, buffer size and callback errors. If output is silent, Settings shows why.
Press Esc to close.

Run `fast-forward launcher install` to add Fast Forward to your Omarchy app launcher and open `.ffp`
songs from the file manager. Press Super+Space, search for Fast Forward, and press Enter to open it.
If you move the binary, run the install command again from its new location. Run
`fast-forward launcher remove` to remove the entry, icon, and song file type. Both commands report
if a desktop or MIME cache tool is missing.

| Keys | Action |
| --- | --- |
| Space | Play from the current playhead or stop in place |
| R, Home | Record, seek to beat zero |
| L, C, I, X | Toggle loop, click, patch panel, or mixer |
| J / Down, K / Up | Select and arm the next or previous track |
| A | Add a MIDI track |
| Shift+A | Add an audio track |
| M, - / = | Toggle mute, lower or raise volume by 1 dB |
| S, `[` / `]` | Toggle solo, pan left or right by 0.1 |
| H | Toggle Hum to MIDI on the selected note track |
| N, T | Start a rename or tempo command |
| B | Choose an instrument for the armed track |
| Ctrl+, | Open audio input and output settings |
| Ctrl+Z, Ctrl+Shift+Z | Undo, redo |
| Ctrl+O, Ctrl+S | Open, save |
| `:`, `?`, Esc | Open the command prompt, show keys for the focused pane, dismiss |

Use **Open** and **Save** beside the song name, or their shortcuts. The system picker starts in
`Fast Forward` inside your Music folder. Save writes to the current file if the song already has one.
Close the window to quit. If there are unsaved changes, use the buttons or press Esc to cancel.
S and D also answer the prompt when keyboard MIDI is off.

The track list and timeline form one arrangement pane, focused at startup. Track keys such as
M, S and B and clip keys such as D and Enter both work there without Tab. Track keys also work in
the other panels unless that panel uses the key itself: the piano roll keeps `[` / `]` for its grid,
and the mixer keeps M, S, L, R, the arrows and `-` / `=` for its strips.
Press Tab to cycle through the open panels: arrangement, piano roll, mixer, and patch panel. The
focused panel has an accent outline. Press `?` for that panel's shortcuts, then **Show all** for the
full list. In the arrangement:

| Input | Action |
| --- | --- |
| Left / Right | Move the bar cursor back or forward and scroll it into view |
| Up / Down or K / J | Select the previous or next track without changing the bar; arm it if it's a note track |
| Ctrl+`=` / Ctrl+`-` | Zoom time around the bar cursor |
| P | Seek to the bar cursor |
| O | Open the audio import prompt at the cursor, using the selected track if it's an audio track |
| G | Edit the selected audio clip's gain in dB |
| Ctrl+Up / Down | Raise or lower the selected audio clip's gain by 1 dB |
| Enter | Open the piano roll on a note track, adding a one-bar clip if the bar is empty |
| Shift+Left / Right | Move the clip by one bar |
| Shift+Up / Down | Move the clip to the adjacent track of the same kind and select it |
| D | Duplicate the clip after its last repeat |
| Alt+Left / Right | Shorten or lengthen the clip by one bar |
| Alt+Shift+Left / Right | Move an audio clip's left edge by one bar, changing its source offset |
| `,` / `.` | Decrease or increase the clip's repeat count |
| Delete / Backspace | Remove the selected slice, else the selected clips, else the selected track |
| Shift+L | Set the song loop range to the clip's full span |
| Click a track header | Select the track and clear the clip choice, so Delete removes the track |
| Click a lane | Select the track or clip; move the playhead to the clicked bar only when stopped |
| Double-click an empty bar on a note track | Add a one-bar clip and arm its track |
| Double-click a note clip | Open the piano roll drawer on that clip |
| Shift+click a clip | Add it to the selection or deselect it |
| Ctrl+C / X | Copy or cut the selected clips |
| Ctrl+V | Paste at the playhead on the selected track, keeping time and track offsets |
| Drag a clip's body | Move it to another bar or track; hold Alt to duplicate |
| Drag a clip's right edge | Trim or extend it with repeats |
| Drag an audio clip's left edge | Trim its start |
| Ctrl during a clip drag | Snap to beats instead of bars, including when dragging fades |
| Right-click a clip | Remove the clip |
| Esc during a drag | Cancel without editing |
| Click the ruler | Seek to the start of the clicked bar, even during playback |
| Vertical wheel | Scroll tracks without arming a different track (also works over the track list) |
| Horizontal wheel or Shift+wheel | Scroll bars |
| Ctrl+wheel | Zoom time around the pointer; wheel up zooms in |
| Alt+wheel | Resize all track rows; wheel up makes them taller |

Audio clips show their source waveform; a hatched `missing` clip marks a file that cannot be read.
Save a new project before importing audio. Select its audio track or pass `--track t2` to
`fast-forward audio import` to import onto that track.

The drag outline shows where the clip will land. A muted outline marks an invalid drop. The clip
changes only when you release the mouse button.

To lay out a short arrangement in a new project, press Enter on the starter MIDI track to add a clip
at bar 1. Press Esc to return to the arrangement, `.` to repeat the clip across
bars 1 and 2, then D to make a copy at bar 3. Press Shift+Right to move the copy to bar 4, `,` to bring
it back to one pass, and Alt+Right to extend it through bar 5. Press Enter on the copy to open the
piano roll. Each clip edit takes one undo step. If an edit would overlap another clip, the status line
explains why it was refused.

### Automation

With the arrangement focused, press E to show envelopes over dimmed clips. The automation cursor
starts on the first beat of the selected bar. The armed track shows the value at the cursor and
outlines the breakpoint there, if any. Clip edits are disabled until you leave automation mode.

| Keys | Action |
| --- | --- |
| E / Esc | Leave automation mode and select the bar containing the cursor |
| V | Show the next automation target |
| J / K | Select the next or previous track; arm it if it's a note track |
| Left / Right | Move the cursor one bar |
| Alt+Left / Right | Move the cursor one beat |
| `,` / `.` | Jump to the previous or next breakpoint |
| Enter | Add a breakpoint at the envelope's current value, or the base value if there is no lane |
| Up / Down | Raise or lower by 1 dB or 1 semitone; add a breakpoint if needed |
| Shift+Up / Down | Raise or lower by 0.1 dB or 10 cents |
| Shift+Left / Right | Move the breakpoint and cursor one bar |
| Alt+Shift+Left / Right | Move the breakpoint and cursor one beat |
| G | Open the prompt to type an exact breakpoint value |
| Delete / Backspace | Remove the breakpoint at the cursor |
| Ctrl+Backspace | Remove the lane |
| U | Switch the lane off or on without losing its breakpoints |
| Ctrl+Z / Ctrl+Shift+Z | Undo or redo one edit |

| Mouse | Action |
| --- | --- |
| Envelope click | Add point at the envelope's value |
| Empty space double-click | Add point at the pointer's height |
| Point click | Select point |
| Point drag | Move point; hold Shift for finer value changes |
| Point right-click | Remove point |

Mouse edits snap to bars, or beats with Ctrl. Press Esc to cancel a drag. Hover over a point to see its
value. A breakpoint cannot move before beat zero or closer than one tick to its neighbour. A red
volume value in the track header marks an enabled volume envelope; the number is still the base value.

### Piano roll

When the piano roll is focused, these shortcuts apply:

| Keys | Action |
| --- | --- |
| Arrows, Page Up / Down | Move the cell cursor by a grid step, a semitone or an octave |
| Enter | Add a note at the cursor or select the note under it |
| Shift+Arrows | Move selected notes |
| Alt+Left / Right | Shorten or lengthen selected notes |
| `,` / `.` | Lower or raise velocity by 10 |
| V | Show / hide velocity lane |
| Delete, Backspace | Remove selected notes |
| Ctrl+A | Select all notes in the clip |
| Ctrl+C | Copy selected notes |
| Ctrl+V | Paste at the cursor |
| Ctrl+U | Quantize selection to grid |
| G / Shift+G | More / less swing on selection |
| Esc | Cancel a drag or close the drawer |
| Alt+Up / Down | Grow or shrink the drawer |
| `[` / `]` | Use a finer or coarser grid |
| Ctrl+`=` / Ctrl+`-` | Zoom time around the cursor |
| P, Shift+L | Seek to the cursor, set the loop range from selected notes |

A paste is refused if any copied note would start past the first pass of a repeated clip.
Swing snaps selected notes to the grid before delaying every other grid line.

Click a note to select it or Shift+click to add to the selection. Double-click an empty cell to add a note.
Drag note bodies to move them, right edges to resize them, or empty space to select a box. Right-click a
note to remove it. Hold Alt to turn off snap. Scroll to change pitch range, Shift+scroll to pan time,
Ctrl+scroll to zoom around the pointer, or Alt+scroll to change pitch row height. Click the ruler to
seek or drag across it to set and enable a loop.
A drag previews the edit and saves one undo step on release.

The keyboard strip labels each C and outlines the pitch under the pointer. It doesn't audition or
select notes. During playback, keys light for scheduled notes in the displayed clip, including
repeats. Notes use the track's colour; quieter notes blend further into the background.

The velocity lane under the roll shows a stem at each note's start. Taller stems are louder.
Hover near a stem to read its velocity in the gutter. Drag a stem up or down to change its note
or all selected notes together; Shift+press adds a note, and release saves one undo step.
`,` and `.` still change the selected velocities by 10. The lane gives way when the drawer is
too short. Press V to hide or show it.

The right edge of each track header shows left and right levels, even with the mixer closed.
The headers, mixer strips and master meter in the transport bar all show current levels, with thin
peak marks that fall back as the sound fades. A red tip marks a channel whose current reading is
above 0 dBFS. It clears on the next reading at or below 0 dBFS, even if the peak mark is still at
full scale. This is a live sample-peak indicator (after limiting on the master), not a true-peak
meter or a latched clip indicator.

Press X to open and focus the mixer, or press X again to close it. The mixer opens below the
piano roll when both are visible. Drag the mixer's top edge to resize it, or use Alt+Up / Alt+Down
while it has focus. Fast Forward remembers each height separately and starts with both panels
closed. The mixer shows tracks and returns in order with the master pinned on the right.

| Mixer keys | Action |
| --- | --- |
| Left / Right | Select and scroll to a strip; selecting a note track arms it |
| Up / Down | Select volume, pan, or a send |
| `-` / `=` | Step volume or send by 1 dB, or pan by 0.1; `=` adds a missing send at -12 dB |
| `0` | Reset volume to 0 dB or pan to centre, or remove the selected send |
| M / S | Toggle mute on a track or return, or solo on a track |
| Shift+L | Toggle the limiter on the master strip; plain L still toggles the loop |
| Shift+R | Add a return with reverb; plain R still records |
| Delete / Backspace | Remove the selected track or return; does nothing on master |
| Esc | Cancel a drag, or close the mixer and focus the track list |

Click a strip to select it and focus the mixer. Clicking a note track also arms it. Click M, S, or LIM
on the strip to toggle mute, solo, or the limiter. Drag volume and send values vertically (1 dB per
4 px), or pan horizontally (0.01 per px). A drag previews the value until you release to commit one
undo step; Esc cancels it. Double-click a value to reset it, or scroll over it to step it like `-` / `=`.

Use `return effect` commands in the `:` prompt to edit return effects.

Press I to show the selected track's patch on the right, with its blocks, parameter values, and cables.
When the patch panel is focused:

| Keys | Action |
| --- | --- |
| Up / Down | Select a parameter |
| Left / Right | Nudge the value down or up |
| Shift+Left / Right | Nudge by a larger step |
| Enter | Fill the prompt to type an exact value |

Each nudge is one undo step. To nudge a factory patch, press Y when asked to copy it and edit the copy,
or Esc to cancel. Use the prompt or shell to add or remove blocks and cables.

In the `:` prompt, type the same command you would after `fast-forward`, such as `note add t1 C4 0 1 --vel 90`.
Use Up and Down for history. Multi-line results appear in an overlay; Esc closes it. `-p`, `serve`,
and `batch` are not available at the prompt.

### Choose an instrument

Press B outside the mixer to browse patches and kits for the armed note track. The picker starts on the
current sound (`*`). Use Left and Right to change category, Up / K and Down / J to move through
results, or Home and End to jump to either end. Press `/` or Ctrl+F, or click the search field,
to filter the current category by name, category or tags. Each search term must match, regardless
of case. Press Down or Enter in the search field to return focus to the results without assigning.
Esc clears the search if it has text, or closes the picker otherwise. B closes the picker when
the results have focus.

Moving the highlight auditions the sound; Space plays it again. Neither edits the project.
Press Enter with the results focused, or click a row, to assign the sound. Ctrl+Z undoes an assignment.
Melodic previews use the track's first note if it has one, or C4 otherwise. Drum previews use
the patch's [preset pitch](patches/drum-sounds.md), at velocity 100 with a quarter-beat gate.
Drum patches still play notes at their written pitches. Kits preview a fixed two-second beat
using their mapped pads.

The CLI browses the same catalog. Add `--pitch` to hear a kit's receive pad instead of the beat:

```bash
fast-forward patch list --kind kit --category drums --json
fast-forward patch audition factory:drums
fast-forward patch audition factory:drums --pitch 38
fast-forward track patch t1 factory:drums
fast-forward undo
```

A bare name resolves to a project sound first if the project and factory library contain the same
name. Use the `factory:<name>` ID to select the factory sound explicitly. For sound designs and
credits, see [Factory voice provenance](patches/PROVENANCE.md).

## Install the agent skill

Run `fast-forward skill install` once to put the Fast Forward skill and its command reference in
`~/.agents/skills/fast-forward/` for pi, Codex, and Gemini. If `~/.claude/` exists, the command
links the shared copy from `~/.claude/skills/fast-forward`. No Fast Forward session is needed.

## Import an Ableton Live 11 arrangement

```sh
fast-forward import ableton 'Live Project/My Set.als' --out 'Converted Songs' --json
```

This creates a new `.ffp` and a conversion manifest. It needs Python 3.10+ (`python3` on PATH),
`ffmpeg` and `ffprobe` for audio, and `rubberband` for time stretching or warped pitch shifts
beyond one octave. No checkout, running session or Ableton installation is needed. Use
`--project-dir` if the set isn't in the Live project root, and repeat `--search-dir` for additional
media folders. The output defaults to the set's name; `--name` changes it. Existing projects and
manifests are not overwritten.

Conversion does not reproduce Live's sound. Read the manifest for missing media, silent MIDI
instruments, unmapped automation, and mix/effect differences. Run
`fast-forward skill --reference ableton-import` for the included repair and comparison workflow.

## Edit a live project

Run `fast-forward open song.ffp` for a window or `fast-forward serve song.ffp` for a headless session. To start fresh,
omit the filename or use `fast-forward project new song.ffp` to create a file with the same two starter tracks.
`fast-forward serve` prints `listening` when ready. In another terminal, leave off `-p`:

```bash
fast-forward note add t1 C4 0 1
fast-forward undo
fast-forward redo
fast-forward status --json
fast-forward save song.ffp
fast-forward quit
```

`fast-forward save` reuses the current file if there is one. `fast-forward open FILE --discard` and `fast-forward quit --force`
throw away unsaved changes; without those flags, the commands refuse to do so. Ctrl+C in the serving
terminal also discards unsaved changes. The last 500 undo steps are kept in memory and lost on exit.
Both session types support `fast-forward measure` and `fast-forward render out.wav`. To install without window dependencies,
add `--no-default-features` to the Cargo install command and start sessions with `fast-forward serve`.

### Play the live project

`fast-forward play` starts at the current beat. `fast-forward stop` releases sounding notes and holds the position;
stop again to return to the loop start or beat zero. `fast-forward seek 8` moves the playhead to beat eight.
Tempo changes keep the current beat. Edits to notes and synth settings take effect during playback.

`fast-forward open` and `fast-forward serve` open the default stereo output at the device's sample rate. It prefers PipeWire and
requests the saved buffer size, or 256 frames on first launch. Use `--buffer N` to override it for
this launch (32–2048 frames); if the request is refused at launch, the host's default is used.
`fast-forward audio buffer 32` makes the same live change as Settings and remembers it on this machine, not
in the project. The host can grant a different size; run `fast-forward status` to see the current buffer. If no device opens, or if you pass
`fast-forward serve --no-audio`, a silent clock keeps the transport and commands working.

On the Steinberg UR28M, PipeWire reported 48 kHz and 256 frames. The `ff` stream's `pw-top` error
count stayed at zero for 60 seconds. `ps -Lo comm,cls,rtprio -p PID` showed the callback thread
(`pw_out`) at `TS`. A test build with cpal's `realtime-dbus` promoted it to `RR` at priority 10,
but the feature is off in the checked-in build: it pulls in `audio_thread_priority` (MPL-2.0),
which the repository's dependency policy rejects.

### Check an audio input

Every session starts with input off. In Settings (`Ctrl+,`), open the microphone menu and select
an explicit device (the ID is next to the name), or choose **Off**. Tab to a menu, press Enter,
then use the arrow keys and Enter to choose. **Refresh inputs** updates the list without opening
an input. If a selection fails, reopen the menu and choose **Refresh inputs** before trying again.
Esc closes the dropdown before closing Settings.

Use **Track input** to choose a track without arming it, then select a channel or **Off**. Use
**Other channel…** to enter a channel number that isn't listed. Settings shows the saved channel
even when it's unavailable, and shows the selected track's input peak while capture is active.

From the CLI, copy the exact host-qualified ID from the list, not the display name. For example,
if the list shows `pipewire:alsa_input.usb-Mic`:

```bash
fast-forward input list --json
fast-forward input select 'pipewire:alsa_input.usb-Mic'
fast-forward input status --json
fast-forward input off
```

All four commands support text and `--json`. `fast-forward status` also includes the input summary. In JSON,
`peaks_dbfs[0]` is channel 1, and `null` means no level. Check `state`: an `active` input can be silent,
while `lost` or `error` means capture is unavailable. Selection fails if more than one input reports
the same ID or if the stream doesn't deliver samples within 500 ms. If the device disconnects, plug
it in and select it again; Fast Forward never switches to another input or reconnects on its own.

Input peaks work while playback is stopped. These commands don't record audio, change the OS default,
or edit the project. The choice lasts for the session and isn't saved or undoable. They don't accept
`-p` or work in `fast-forward batch`. `--no-audio` disables capture as well as playback output.

Use `fast-forward track input t1 2` to assign a track to channel 2, or `fast-forward track input t1 off` to clear it.
Either kind of track can use any channel from 1 to 65535, and tracks can share a channel. This is
an undoable project edit and also works with `-p`. The project saves only the channel number, not
the selected device. See assignments in `fast-forward track list` or `fast-forward state`.

`fast-forward input status` lists each track by ID with its assignment, availability and peak. Unassigned
tracks are `off`; an assigned channel that the current input can't provide stays assigned and is
`unavailable`. Track input peaks are measured before mute, solo, pan and volume.

#### Optional hardware check (not run)

1. With permission, connect an interface with two distinguishable inputs. Start a scratch session
   with `fast-forward open` and compare Settings with `fast-forward input status --json`: both should show Off. Note
   the OS, host, interface and reported configuration without publishing local device IDs.
2. Add a track, select that interface and assign channel 2 to the track. With playback stopped,
   send a signal to channel 1 only, then channel 2 only. Compare the track peak in Settings and the
   CLI. It should respond only to channel 2. No input should play through, create a clip or save samples.
3. Unplug during signal and check that both clients report loss and clear the peak. Change the
   system default, then reconnect. Neither should resume capture; select the input again to restart.
4. Select Off, save and restart. Check that channel 2 is still assigned and no device is selected.
   Log what you actually observed, including skips, errors and the backend used.

### Play and record from a MIDI keyboard

Start the session with the keyboard connected. `fast-forward midi list` shows which inputs are connected.
After plugging in a keyboard, run `fast-forward midi rescan`, or use `fast-forward midi connect UR28M` with a unique part
of the port name. To run without MIDI input, use `fast-forward serve --no-midi`. Opening a project with
`fast-forward open FILE --no-midi` disables MIDI for the rest of that session.

The first note track is armed by default. To play a different instrument, add another note track
with `fast-forward track add keys`, then pass the returned track ID to `fast-forward track arm`. The armed track plays
keys even when the transport is stopped, unless it is muted.

```bash
fast-forward click on
fast-forward record
# Play the keyboard.
fast-forward stop
fast-forward note list t1
fast-forward undo
```

`fast-forward record` starts playback if needed. Run it again to end the take without stopping, or use
`fast-forward stop` to do both. Notes appear when the take or loop pass ends, with one undo step per nonempty
pass or take. On the armed track, each note goes into the clip you played over, extends the previous
unlooped clip if it ended less than a bar ago, or starts a new clip. Playing over a looped clip adds
your notes to every pass.
The metronome plays in 4/4 and is never rendered. Recording keeps pitch, velocity and block timing.
It does not quantize or capture pedals, pitch bend, or other controllers.

### Play and record hummed notes

Hum converts one pitched voice into notes on the armed note track. It does not play back or
save the incoming audio. Start a live session with working audio output; no MIDI device is needed.

In the window, choose a microphone and assign an input channel to the note track in Settings
(`Ctrl+,`). Close Settings and click **H** in that track's header, or select the track and press
`H`. The header shows whether hum is off, listening, or lost.
Click or press `H` again to turn listening off. Enabling hum on another note track moves it there.

On the command line, choose an input ID from `fast-forward input list --json`, then assign its channel
explicitly:

```bash
fast-forward input select '<device-id>'
fast-forward track arm t1
fast-forward track input t1 2
fast-forward hum enable
fast-forward hum status --json
fast-forward record
# Hum into channel 2.
fast-forward stop
fast-forward note list t1
fast-forward hum disable
fast-forward input off
```

While hum is active, it has exclusive use of the armed track's live keyboard input. Physical MIDI
keys are muted, including keys held when hum starts. After disabling hum, press a key again to
play it. `fast-forward hum disable` releases the hum reader but leaves the selected input running for meters;
use `fast-forward input off` to stop capture. Hum is session-only and cannot be used with `-p` or `fast-forward batch`.

`fast-forward hum status` reports `off`, `active`, or `lost`, the route and capture generation, held MIDI
pitch (or `null`), and discarded frames and edges. A device loss, device or channel change, arm
change, or project open releases the binding. Set up the desired route and run `fast-forward hum enable`
again. There is no fallback mic or automatic re-enable.

The detector accepts 32–96 kHz capture. It analyzes a 64 ms window every 10 ms and requires
successive agreeing estimates before attacking a note. Separately, the worker checks a bounded
8192-frame queue and discards stale backlog above 100 ms of capture time. A detected note plays
at the next available output buffer, with device buffering on top. The take uses that output
boundary for its timing, not the acoustic onset. There is no round-trip calibration.

#### Optional human-only check (not run by automation)

Use headphones and an explicitly selected microphone on a scratch project. Follow the commands
above with its assigned channel, hum two notes during a take, then check `fast-forward note list t1` and
undo the take with `fast-forward undo`. Finish with `fast-forward hum disable` and `fast-forward input off`. Automated checks use
only synthetic input.

## Command cheat sheet

`fast-forward commands` lists the commands and `fast-forward commands --json` adds types, ranges, defaults, and examples.
Use `fast-forward note --help` for the group or `fast-forward note set --help` for a single command.

Omit `-p` to work live, or add `-p song.ffp` before the command to work on disk. You can read the
saved copy of the live project with `-p`, but cannot edit it that way. In `fast-forward commands --json`,
`needs_app` marks commands that only work live.

| Command | What it does |
| --- | --- |
| `state --json` | Read the whole project, including track kinds and clips. |
| `track list --json`, `note list t1 --from 0 --to 4 --json` | List tracks with their kind and clip and note counts, or list a note track's notes. Note ranges include the start and exclude the end. |
| `track add lead`, `track add drums --audio` | Create a note track or an audio track. |
| `track rename t1 bass`, `track remove t1` | Rename or remove a track. |
| `track patch t1 beats`, `track add drums --patch beats` | Assign a patch or kit to a note track. |
| `kit new beats [--from KIT]`, `kit rename beats groove`, `kit remove groove` | Create, copy, rename, or remove a kit. Unassign a kit before removing it. |
| `kit pad set beats C2 init --pitch C3 --label Kick`, `kit pad remove beats C2` | Set or remove the pad for a receive note. |
| `kit list --json`, `kit show beats` | Inspect kit references, assigned tracks, and pads. |
| `patch list --json` | Inspect patches, kits, and their track and pad usage. |
| `track volume t1 -6`, `track mute t1` | Set gain in dB and toggle mute. Pass `on` or `off` to set mute explicitly. |
| `track pan t1 -0.3` | Set stereo position from -1 (hard left) to 1 (hard right), with 0 at centre. |
| `track solo t2` | Hear only the soloed tracks. Omit `on` or `off` to toggle. |
| `master volume -3`, `master limiter off` | Set the whole mix's gain in dB or bypass its limiter. Omit `on` or `off` to toggle. |
| `return add verb --effect reverb`, `return remove r1` | Create a shared effect return, or remove it and all sends to it. |
| `return volume r1 -6`, `return pan r1 0.3`, `return mute r1` | Set a return's gain, pan, or mute. |
| `return effect add r1 delay`, `return effect set r1 delay1.mix 0.5`, `return effect remove r1 delay1` | Add, edit, or remove a return effect. |
| `send set t1 r1 -12`, `send remove t1 r1` | Set a track's send level in dB or remove the send. |
| `mixer --json` | Read master, track, and return settings, including sends and return effects. |
| `meters --json` | Read current track, return, and post-limiter master peaks and limiter reduction in a live session. Silent levels are `null`. |
| `measure --return r1 --json` | Render and measure one return fed by audible tracks, without the master. Use either `--return` or `--track`, not both. |
| `clip add t1 8 4`, `clip list [track]`, `clip remove c1 c2` | Add an empty note clip, list clips with note counts or audio file names, or remove clips. |
| `clip move c2 32 [--track t2]` | Move a clip, optionally to another track of the same kind, keeping its clip and note IDs. |
| `clip copy c1 16 [--track t2]` | Copy a clip to a new start, optionally on another track of the same kind. The copy gets new clip and note IDs. |
| `clip length c1 8` | Change the length of one pass, keeping the repeat ratio. Move or remove notes that start at or after the new pass end first. |
| `clip span c1 10` | Set the arrangement duration to ten beats without changing the content. A four-beat clip plays two full passes and half of the third. |
| `clip loop c1 4` | Set the span to four full passes. The count is 1–1000 and applies to live playback and renders. |
| `note add t1 C4 0 1 --vel 90`, `note set n1 --length 0.5` | Add or change a note. Note IDs are unique across tracks. |
| `note remove n1 n2`, `note clear t1 --from 0 --to 4` | Remove notes by ID or by starting beat. |
| `tempo set 100`, `loop set 0 4`, `loop on`, `loop off` | Change tempo or loop settings. |
| `play`, `stop`, `seek 8` | Control the running session's playhead. |
| `audio info drums/kick.wav --json` | Inspect the format, channels, sample rate, and duration of a WAV, FLAC, MP3, or Ogg Vorbis file. No project needed. |
| `audio import drums/loop.wav --start 8` | Import a file as a clip on a new audio track. Use `--track t2` for an existing audio track or `--length 4` to override the clip length in beats. |
| `audio offset c4 0.35` | Start the clip 0.35 seconds into its source file. The offset must be before the end of the file. Use `clip move` or `clip length` to adjust the clip on the timeline. |
| `audio gain c4 -4.5` | Set one audio clip's gain, from -60 to +12 dB. |
| `audio list --json` | List the project's audio files, their duration when readable, and the clips or sampler blocks that use them. Each file is marked `ok`, `missing`, or `unreadable`. |
| `save other/song.ffp` | Save the live project to another folder and copy its referenced audio there. Missing files are skipped; identical files are reused. A conflicting file stops the save without overwriting it. |

Pan uses a constant-power law with unity gain on both channels at centre; solo overrides mute,
so a muted track still plays when soloed. Post-fader sends route several tracks to a shared effect
return in both playback and renders.

The master limiter is on by default and caps true peaks at -1.0 dBTP. In `fast-forward measure --json`,
`limiter_reduction_db` shows the largest reduction (0 if none). Use `fast-forward master limiter off` to
hear the raw sum. `fast-forward measure --track t1` measures before the master. Live playback has 1 ms of
lookahead delay; renders remove it. The live metronome is added after the limiter. Project files
must include `"master": {"volume_db": 0.0, "limiter": true}` or equivalent settings.

A track holds either note clips or audio clips. Its kind is fixed when you add it. Note commands,
`clip add`, `track patch`, and `track arm` refuse audio tracks. Save a new session before importing.
Fast Forward copies imported files to `audio/` beside the project unless they're already inside the
project folder, and stores their relative paths. Undo removes the clip but keeps the copied file.
Imported clips play in live sessions and are included in `fast-forward render` and `fast-forward measure`. They play at their
original speed regardless of project tempo. `fast-forward status` lists missing files, and renders and measurements fail
until the files are restored or the clips are removed.

A kit maps up to eight receive notes to patches. New pads default to play pitch C4 (MIDI 60)
with the patch name as the label. Replacing only the patch keeps the pad's label and play pitch.
Edits to a shared kit apply to all tracks assigned to it. To change one track, use
`fast-forward kit new alternate --from beats` and `fast-forward track patch t2 alternate`. The copy has its own pad
map but still references the same patches. These commands save the map; kit playback is not yet available.

A clip covers a range of beats. `note add` uses the clip at the note's start, extends a nearby earlier
unlooped clip, or creates a new one. `clip loop` repeats one clip; `loop on` repeats a range of the song
during live playback. `clip list --json` reports the pass `length` and arrangement `span` in beats.
Its `loops` counts passes that start, including a partial last pass. In `fast-forward state --json`,
`span_ticks` stores the arrangement duration in ticks (960 per beat); old projects with `loops` still
load. The project uses `format_version` 2, each track has a
`kind` (`notes` or `audio`) and a `clips` array, and each clip has an `audio` field (`null` for note
clips). For example, `tracks[0].clips[0]` after adding a note at beat zero:

```json
{
  "id": "c1",
  "start": 0.0,
  "length": 4.0,
  "span_ticks": 3840,
  "audio": null,
  "notes": [{"id": "n1", "pitch": 60, "start": 0.0, "length": 1.0, "vel": 100}]
}
```

`batch` applies all edits or none. It saves once in headless mode:

```bash
fast-forward -p song.ffp batch <<'JSONL'
{"cmd":"note add","args":{"track":"t1","pitch":"C4","start":0,"length":1}}
{"cmd":"note add","args":{"track":"t1","pitch":"E4","start":1,"length":1}}
JSONL
```

Use `fast-forward batch` without `-p` for one live undo step. Separate headless invocations do not share undo history.

### Track inserts

Note and audio tracks start with no inserts. EQ and compressors run in chain order during live
playback, rendering, and measurement, before track volume, pan, and post-fader sends.

```bash
fast-forward track insert add t1 eq                          # returns i1 on a fresh project
fast-forward track insert eq t1 i1 2 --frequency-hz 900 --gain-db -4 --q 2
fast-forward track insert add t1 compressor                  # returns i2
fast-forward track insert compressor t1 i2 --threshold-db -24 --ratio 3 --detector t2
fast-forward track insert move t1 i2 1                        # move before the EQ
fast-forward track insert bypass t1 i1 on
fast-forward track insert list t1 --json
fast-forward track insert remove t1 i1
```

Use IDs returned by `add` or shown by `list`. IDs are unique within the project; positions count
from 1 and change when the chain is reordered. The JSON list returns `track` and an ordered
`inserts` array with each insert's `id`, `kind`, `bypassed` flag, and settings. Both edit commands
change only the flags you pass. `fast-forward track insert --help` lists the commands, and `fast-forward commands --json`
shows parameter types and ranges.

EQ starts flat with four configurable bands. `--shape` accepts `low_shelf`, `peak`, or `high_shelf`;
only `peak` accepts `--q`. A band at 0 dB is transparent. Saved frequencies can range from 20 Hz to
20 kHz. At low device rates the EQ uses at most 49% of the sample rate without changing the saved
frequency. The EQ processor passes audio through at rates outside 8–384 kHz.

A compressor's `--detector` is `internal` by default, so it responds to its own input after any
preceding inserts. Set it to another track's ID to duck against that track's instrument or clips.
It reads that source before the source track's inserts and strip, so changing the source's volume,
pan, mute, or solo does not change the detector. The source still follows normal routing: a track
scope includes only the selected track, even if muted or excluded by solo; a return scope includes
only the return fed by audible sends. A detector-only source neither enters nor lengthens either
export. Set `--detector internal` to clear the reference. Removing the detector track clears it too;
undo restores the track and reference.

Bypass passes the signal through unchanged and pauses the insert's processing. In a running
session, reordering or bypassing an insert keeps its state with its ID. Editing a compressor also
keeps its current gain reduction. The same edits work with `-p`, in a live session, and in `fast-forward batch`.

Live EQ edits keep the old response audible while the new filters warm up, then crossfade over
10 ms. Each EQ keeps 1 MiB of stereo history for warming new filters. Extreme bass settings take
longer: four 20 Hz peaks at +24 dB and Q 12 can take over 13 seconds to apply at 384 kHz after
sustained playback, and a queued edit can stretch that to nearly 30 seconds. This delays the
change in tone, not the audio.

### Timing

`fast-forward note quantize n1 n2 --grid 0.25 --amount 50` moves the selected note starts halfway to the
nearest sixteenth-note grid line without changing their lengths. Omit `--amount` to move all the
way, and end the take before quantizing. The grid counts from song beat zero and uses only lines
inside the first pass of a repeated clip, or from the start of an unrepeated clip to just before
the next clip on the same track, if there is one.

`fast-forward note swing n1 n2 n3 --grid 0.25 --amount 60` snaps the selected notes to the grid and delays
its offbeats. Running swing again replaces the delay instead of stacking it. Delays use whole
ticks and stay below half a step, so grids of one or two ticks stay straight.

`fast-forward note copy n1 n2 n3 --to 8 --clip c2`

The earliest copy starts at beat 8 and the rest keep their spacing; omit `--clip` to copy into
the source clip. If the destination clip repeats, every copy must start in its first pass.

### Play a recording across the keyboard

On a saved project, make a sampler patch and set its root note:

```sh
fast-forward patch new choir
fast-forward block add choir sampler
fast-forward sample set choir sampler1 ~/samples/choir-c4.wav
fast-forward block set choir sampler1.key C4
fast-forward cable add choir sampler1.out out.in
fast-forward track add choir --patch choir
```

With a live session, pass the ID returned by `fast-forward track add` to `fast-forward track arm` to play the sampler
on your keyboard. Add `-p song.ffp` after `fast-forward` to run the setup commands without a live session.
`sample set` copies files outside the project folder into `audio/`. The sampler plays the recording
once per note, sums stereo to mono, and plays faster and shorter above the root note. Use `fast-forward audio
list --json` to find its file under `choir.sampler1`, or `fast-forward patch audition choir` to hear it live.

## Verification

CI runs the full `bash tools/check.sh` gate on every pull request. Locally, run only the checks scoped to your changes.
To run the full gate by hand, use `bash tools/check.sh`, or `mise exec -- bash tools/check.sh` if the mise tools aren't on your `PATH`.
Use `bash tools/check.sh clippy test headless` to run the lint and test steps, including the build without a window.
For factory voice changes, `bash tools/installed-library.sh` uses Python 3 to check that a fresh installation
lists, assigns and renders all 14 factory patches from an empty directory without a server or audio devices.
Add `--with-kits` to also check the `drums` factory kit.

For window changes, run `bash tools/shot.sh <scene>` and look at both pictures. Leave out the scene name to run
all scenes in `tools/shot/`. The script needs `sway` with its bundled `swaymsg`, `grim`, `wtype` and ImageMagick's
`magick`. It builds a launcher that requires Linux Landlock ABI 3 or later and confines Fast Forward writes to
the temporary directory.
It checks exact theme colours and saves 1280×720 PNG files in `target/shots/`, named `<scene>-dark.png` and
`<scene>-light.png`. Set `FF_SHOT_SIZE=480x420` to check a narrower window; the size is added to the filenames.
In a scene, use quotes or backslash escapes for `ff` arguments that contain spaces.
The script does not expand variables or run shell code from scenes. After a key that adds a track, use
`wait track t2` to wait up to 10 seconds for that track to appear before issuing a command that needs it.

This repository has no licence yet.
