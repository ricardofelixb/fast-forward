# e02s02 — Hear a patch while browsing

## 1. Story

As a person at the desk, I hear each instrument as I move through the picker, so that I choose by ear instead of
by name, and an agent can play any patch with one command.

## 2. Type, risk, context

- Type: feature. Risk: P1. BCPs: 5.
- Depends on: e02s01.
- Shared reference: specs/epics/e01-fast-forward-v1/architecture.md §2, §4, §5 and §6.

Accepted limits: one note, not the track's part. One audition at a time: a new one replaces the one sounding. The
MIDI keyboard keeps playing the track's current patch until Enter. The audition is added to the mix with no limiter,
so over a loud song it can push the output past full scale, as a played keyboard can. There is no command to end
an audition early other than `stop`. There is no setting to turn the picker's sound off. A delay or reverb tail is
cut with a 10 ms fade when the next audition starts. An audition is never recorded, rendered or measured.

## 3. Context

After e02s01 the picker lists patches and assigns one with Enter, in silence. The only ways to hear a patch are to
assign it and play, or to play the MIDI keyboard on the armed track.

The live engine can already change a track's patch without a click: `live_changes` compiles the new patch on the
session thread (`graph::build`), `Message::Edit` carries it through the ring, `Mixer::change` swaps it in and fades
the old one over `fade_frames` (10 ms), `Mixer::retired_patch` hands the old one back and the session thread frees
it in `EngineInput::reclaim`. While a fade runs, `Mixer::ready` makes the engine leave the next change in the ring.
`Mixer::keyboard` already triggers a note on a compiled patch from outside the project's notes.

This story adds a second, tiny path of the same shape: an audition is a compiled copy of one patch that belongs to
no track, with one note and a gain, held in one slot of the mixer. Nothing in the project changes, so nothing is
undone, saved or sent to other clients as an edit. The picker uses it through a new registry command, the only way
`ff-ui` may reach the engine.

Rejected on the way: assigning on every move (fills the undo history), and swapping the track's own compiled patch
for the preview (`Change::Block` addresses blocks by index, so a `block set` or an undo during the preview would
land in the wrong patch, and a crash or a close would leave the swap to be undone).

Files touched: `crates/ff-core/src/registry.rs`, `crates/ff-core/src/model/document.rs`,
`crates/ff-dsp/src/mixer.rs`, `crates/ff-dsp/src/lib.rs`, `crates/ff-engine/src/live.rs`,
`crates/ff-engine/src/session.rs`, `crates/ff-cli/src/output.rs`, `crates/ff-ui/src/patch_picker.rs`,
`crates/ff-ui/src/app.rs`, `crates/ff-ui/src/keys.rs`, `crates/ff-dsp/tests/audition.rs` (new),
`crates/ff-engine/tests/audition.rs` (new), `crates/ff-engine/tests/realtime.rs`,
`crates/ff-cli/tests/audition.rs` (new), `crates/ff-cli/tests/snapshots/commands__commands_json.snap`,
`crates/ff-cli/tests/snapshots/commands__commands_text.snap`, `crates/ff-ui/tests/patch_picker.rs`, `README.md`,
`AGENTS.md`.

No new external packages.

Reason for Depth: the audition slot is one small type in `ff-dsp` that owns its compiled patch, its note and its
fade, so the mixer's track code, the offline render and the project model do not learn about previews.

Dependents of the code this story changes (no impact map came with the task; found by reading the code):

- `Mixer::process` is shared by live playback and by `ff render` and `ff measure` (architecture §4). Offline output
  must not change. `crates/ff-dsp/tests/render.rs`, `crates/ff-dsp/tests/measure.rs` and
  `crates/ff-cli/tests/notes_to_wav.rs` with its snapshots cover it and must pass unchanged.
- `LiveEngine::process` is the audio callback. `crates/ff-engine/tests/realtime.rs` counts its allocations and
  frees. Its existing test must pass unchanged and a new one covers audition traffic.
- The session-to-audio ring and the return ring hold 128 messages each. `EngineInput::push` queues in `pending`
  when the ring is full. Edits, MIDI and transport share them: `crates/ff-engine/tests/live_edits.rs`,
  `live_notes.rs`, `midi_record.rs` and `transport.rs` must pass unchanged.
- A new `Command` variant must be listed where commands are matched without a wildcard: the `commands!` table, the
  `needs_app` list and `validate` in `crates/ff-core/src/registry.rs`, the non-edit arm in
  `crates/ff-core/src/model/document.rs` (near line 376), and `Session::execute` in
  `crates/ff-engine/src/session.rs`, whose last arm answers `cannot execute … on the document`.
- `crates/ff-core/tests/registry.rs` parses every example and fails on a variant without a spec.
  `shortcuts_name_registry_commands` in `crates/ff-ui/tests/shell.rs` fails if the window names an unknown command.
- The CLI and the `:` prompt are built from the registry, so both get the command with no parser work.
  `ff commands` output is pinned by two snapshots.
- `App::execute` in `crates/ff-ui/src/app.rs` opens the "Command output" overlay for any reply object without a
  `command` key. The reply of the new command must carry one, or every preview would open that overlay.
- `crates/ff-cli/src/output.rs` prints `Applied <command>.` for replies it does not know.
- Not covered by any test today: a session command that produces sound without the transport. The new tests are
  the first.

Verified details:

- With `--no-audio`, or with no device, a real-time thread still calls `LiveEngine::process`, so the command and
  the whole path can be tested and used without a sound card.
- `Message::Reset` (opening another project) swaps the whole engine state and returns the old one to the session
  thread, so an audition in the old state is freed there with it.
- `CompiledPatch::pending()` is true only while an audible delay still rings. Offline rendering ends on the rule
  "every sample below −90 dBFS (`QUIET`) and nothing pending" in `crates/ff-dsp/src/render.rs`.
- `measure --track T` is the existing precedent for "this track's level even if muted".
- `Project::apply` answers a session command inside `batch` with `… is not an individual project edit.`, so the
  new variant joins that arm and `batch` refuses it with no new code path.
- The piano roll already names pitches (`crates/ff-ui/src/piano_roll/paint.rs`), so the picker can show one.

## 5. Requirements

#### ADDED: `patch audition` (`crates/ff-core/src/registry.rs`)

- `patch audition <patch> [--pitch P] [--vel N] [--length B] [--track T]`, kind session, needs the app.
  Summary: `Play one note on a patch without changing the project`. Example:
  `ff patch audition warm-pad --pitch C3`.
- Defaults: pitch C4, velocity 100, length 1 beat. Pitch, velocity and length follow the rules of `note add`
  (note name or MIDI number, 1–127, a length above zero) with the same errors.
- `--track T` plays at that track's volume, even if the track is muted. Without it the note plays at 0 dB.
- An unknown patch or track is refused with the errors `track patch` gives, and nothing sounds.
- The wire form is `{"cmd":"patch audition","args":{"patch":"warm-pad"}}`. It is refused inside `batch` like the
  other session commands, with `-p FILE` (`patch audition only works in a running app. Drop -p to use it live.`)
  and without a running app, all by the existing rules.

#### ADDED: The audition voice (`crates/ff-dsp/src/mixer.rs`)

- The mixer has one audition slot beside its tracks. An audition is a compiled copy of a patch at the mixer's
  rate, one note (pitch, velocity, length in frames) and a gain. Its output is added to the mix after the tracks.
- The note starts on the frame the mixer receives the audition and is released after its length. The patch then
  rings out through its own release and effects.
- A new audition replaces the one in the slot: the old one fades out over the mixer's 10 ms fade while the new
  one starts. While that fade runs the mixer reports it is not ready for another, as it does for a patch swap.
- An audition is finished when its note has ended, its voices are free, its patch reports nothing pending and its
  output has stayed below `QUIET` for 100 ms. The mixer then empties the slot and offers the audition back, like a
  retired patch. Nothing in the slot costs nothing per frame.
- Releasing the audition (for `stop`) ends the note at once and lets the tail ring.
- A mixer that was never given an audition produces the same samples as before this story. Offline rendering never
  creates one.

#### ADDED: Through the live engine (`crates/ff-engine/src/live.rs`, `crates/ff-engine/src/session.rs`)

- `Session::execute` answers `patch audition` on the session thread: it looks the patch and track up in the
  current project, compiles the patch there, turns the length into frames at the project's tempo, and sends the
  audition to the audio thread through the existing ring. The reply is
  `{"command":"patch audition","patch":"<name>"}`.
- The callback takes the audition from the ring, puts it in the mixer's slot, and passes displaced and finished
  auditions to the return ring. The session thread frees them in `reclaim`. The callback allocates nothing, frees
  nothing, takes no lock and does no IO for any of this.
- The command does not change the revision, the undo or redo depth or the dirty flag, publishes no new project
  snapshot and is never part of a recording.
- It sounds whether the transport is stopped or playing, and does not move or start the transport. The click and
  the MIDI keyboard are unaffected.
- `stop` releases a sounding audition along with the notes it already releases.
- At most one audition is on its way to the callback at a time, and at most one more waits on the session
  thread, where a newer one takes the waiting one's place. A held arrow key therefore cannot queue a row of
  previews, and an edit or transport command never waits behind more than one audition (one 10 ms fade, as behind
  a patch swap today).
- When the return ring is full, a displaced or finished audition stays where it is until there is room. It is
  never dropped on the audio thread.
- With no audio device the command succeeds and is silent, like `play`.

#### ADDED: From the CLI (`crates/ff-cli/src/output.rs`)

- `ff patch audition warm-pad` prints `Playing warm-pad.` With `--json` it prints the reply.
- `ff commands` and `ff commands --json` list the command, with `needs_app` true. The two snapshots change with
  this story and are committed with it.

#### MODIFIED: The picker plays what it highlights (`crates/ff-ui/src/patch_picker.rs`, `crates/ff-ui/src/app.rs`)

**Before:** moving the highlight changes only the list. Space does nothing while the picker is open. The last
line reads `Enter choose  Esc close`.

**After:**

- Each time the highlight lands on another row (Up, Down, J, K, Home, End, including key repeat) the window sends
  `patch audition <name> --pitch <pitch> --track <track>` for the picker's track.
- The pitch is that of the track's first note (earliest start, lowest pitch among equals), or C4 when the track
  has no notes. Velocity and length are the command's defaults.
- Space plays the highlighted patch again. Opening the picker plays nothing.
- The status line says `Playing warm-pad at C2.` with the patch's name and the pitch as the piano roll names it.
  No overlay opens. An error from the command shows in red and the picker stays open.
- Enter, Esc and `B` behave as in e02s01 and send no audition. A sounding note rings out after the picker closes.
- The last line reads `Enter choose  Space hear  Esc close`.
- The picker's key rows gain `Space` (`Hear the highlighted patch`), and `shortcut_commands()` also returns
  `patch audition`.

#### MODIFIED: Docs (`README.md`, `AGENTS.md`)

**Before:** the README's picker part lists its keys. `AGENTS.md` "Driving `ff`" has no way to hear one patch.

**After:** the README says the picker plays what it highlights and lists Space. `AGENTS.md` gains one line: use
`ff patch audition <patch>` in a live session to hear a patch without assigning it; it is not an edit.

## 17. Acceptance

`bash tools/check.sh` passes and the pull request's `ci` check is green.

Checked without a device, in `crates/ff-dsp/tests/audition.rs`:

- A mixer of an empty project is silent, gives non-silent blocks after an audition of `warm-pad`, and is silent
  again later, with the audition offered back exactly once.
- Two auditions of patches that sound different give different audio, and the same audition twice gives the same.
- A second audition during the first: the mixer is not ready during the 10 ms fade, the first comes back, and no
  sample jumps by more than a fade step allows (no click).
- The gain scales the output: a gain of 0.5 gives half the samples of a gain of 1.
- Release ends the note early: the audition finishes sooner than its length.
- Rendering a song with a mixer that never got an audition equals `ff_dsp::render` of the same song.

Checked without a device, in `crates/ff-engine/tests/audition.rs`, through `LiveEngine::process` and a session
started with no audio and no MIDI:

- `patch audition lead` on a stopped transport makes blocks non-silent, and they fall silent again. The transport
  did not start and its position did not move.
- The revision, undo depth, redo depth and dirty flag are the same before and after, and `undo` still undoes the
  edit made before the audition.
- `--track t1` on a muted track at −12 dB sounds, at a lower level than without `--track`.
- It also sounds while the transport plays, and `stop` shortens it.
- An unknown patch, an unknown track, `--vel 0` and `--length 0` are refused with the existing messages and the
  blocks stay silent.
- Thirty auditions and then a `track mute` sent with no callback run in between: once the callback runs, the mute
  takes effect within 30 ms of audio and the audition left sounding is the last one sent.
- Sent inside `batch`, the command is refused and nothing is applied.

In `crates/ff-engine/tests/realtime.rs`: a new test sends auditions of several factory patches, lets some finish,
replaces others mid-note and resets the project once, calling `reclaim` between blocks. Every `process` call
allocates nothing and frees nothing. The existing test passes unchanged.

Checked through the binary, in `crates/ff-cli/tests/audition.rs`, with `ff serve --no-audio --no-midi`:

- `ff patch audition warm-pad` prints `Playing warm-pad.` and `ff status --json` shows the same revision and
  `undo_depth` as before.
- `ff patch audition nope` fails and names the patches that exist.
- `ff -p song.ffp patch audition init` fails with `only works in a running app`.
- The `commands` snapshots list `patch audition` with its parameters and `needs_app`.

Checked with `egui_kittest` and a real session, in `crates/ff-ui/tests/patch_picker.rs`:

- Opening the picker leaves the status line as it was. Down shows `Playing` with the next patch's name, and the
  revision and undo depth are unchanged. Space shows it again after another message replaced it.
- On a track whose first note is `C2` the status line ends `at C2.`; on an empty track, `at C4.`
- No "Command output" overlay appears while browsing.
- Enter after browsing assigns as before with exactly one undo step.
- `shortcut_commands()` contains `patch audition` and the registry check passes.

Checked by hand on this machine, with sound:

- `B` then holding Down runs through the kit: each patch is heard, none clicks when the next one cuts it off, and
  the sound stops by itself after the last one.
- During playback of a song the preview is heard over it, and the song does not stutter.
- `ff patch audition sub-bass --pitch C2` from a second terminal sounds in the running window.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-core --test registry
cargo test -p ff-dsp --test audition
cargo test -p ff-engine --test audition --test realtime
cargo test -p ff-cli --test audition --test commands
cargo test -p ff-ui --test patch_picker --test shell
bash tools/check.sh
```
