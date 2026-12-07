# e13s07: Teach the path from brief to export

## Requirements
ADDED: the hand-written reference `crates/ff-cli/skill/references/workflow.md`, linked from SKILL.md, and the harness that runs marked examples from the skill against the real binary.

What the reference teaches, in this order, each step with the commands that do it:

1. Brief. Turn the user's description into a short written plan before any command: tempo, key, length in bars, sections, and each track with its role. Infer what can be inferred, state the assumptions, ask only when a wrong guess would waste the draft.
2. Project. `ff project new song.ffp` (a new project already holds a note track `t1` and an audio track `t2`), `ff -p song.ffp tempo set 124`, tracks with `ff track add` and `--patch`, kits from `factory:rack-…`.
3. Draft. Write notes as a `jsonl` file for `ff batch`: all edits apply or none, and it is one undo step live. The batch reply is only `{"applied":N}`, so create clips first, read their IDs with `ff clip list --json`, then add notes. Repeat material with `ff clip loop` and `ff clip copy` instead of writing notes twice.
4. Let the user hear it. `ff render draft.wav` and give the path; in a live session with audio, `ff play`, `ff seek`, `ff loop set` and `ff stop`. Renders are deterministic: the same project gives the same samples.
5. Check your own work. `ff measure --json` for the mix and `--track t1` for each track (`silent`, `clipped_samples`, `peak_dbfs`, `lufs`, `limiter_reduction_db`), `ff clip list`, `ff note list t1`, `ff audio info draft.wav` against the expected length (`bars × 4 × 60 / tempo` plus the tail). Say what these prove: the file exists, has the planned length, is not silent, does not clip and sits at a given level. They do not prove the music is good; the user's ear decides, so report the numbers and ask the user to listen.
6. Revise. One change at a time, by ID; pointers to the targeted-edit and sound references (linked when e13s09 and e13s10 land).
7. Export. `ff render final.wav --bits 24 --rate 44100`, then `clipped_samples` must be 0 and `peak_dbfs` at or under the limiter ceiling; `ff master volume` if the limiter works hard. WAV is the only export format. Save or keep the `.ffp` beside it, since it is the editable song.

Facts confirmed in the walk-through and safe to state: four tracks and 16 bars built through `ff batch` on disk; two renders of an unchanged project are byte-identical; `--bits 24 --rate 44100` works; `ff measure` takes one to two seconds for 16 bars.

The run harness, in `crates/ff-cli/tests/skill.rs`:

- A fenced `sh` block preceded by the comment `<!-- run: NAME -->` is a worked example. Every line in it is one `ff` command; a line may end in `< FILE`, where FILE is a `jsonl` block preceded by `<!-- file: FILE -->`.
- The harness takes the blocks from the bundled text (through `ff skill --reference`), never from a copy in the test, runs the commands in order with the real binary in an empty temporary folder with a private `XDG_RUNTIME_DIR`, and requires each to exit 0. The test then makes its own assertions on the result.
- `run: first-draft` in this reference builds a four-bar song with a kit, a bass and chords, measures it and renders it.

SKILL.md gains the seven steps as a numbered list of one line each and the link to `references/workflow.md`.

Dependents and gaps. The reference leans on reply fields of `ff measure`, `ff render`, `ff clip list` and `ff audio info`; `crates/ff-cli/tests/measure.rs`, `notes_to_wav.rs`, `clips.rs` and `audio.rs` snapshot them, and the run check below reads the ones the text names, so renaming a field breaks a test here. No existing test builds a multi-track song from a batch file and exports it at 24-bit; this example is that test. The parse gate from e13s06 covers every command in the prose.

Accepted limits: one worked example, in 4/4 at one tempo. The reference gives no music theory and no genre recipes; the agent brings those. Playing a rendered file through the user's speakers is left to the user or their player.

## 17. Acceptance
Tests named `skill_workflow*`, run in the default and the headless build, plus the existing `skill_gate*` and `skill_print*`.

- `ff skill --reference workflow` prints the reference with headings for the seven steps and a section stating what the checks do not prove.
- `run: first-draft` runs clean. Afterwards: `ff -p song.ffp measure --json` is not silent with `clipped_samples` 0; every track that holds notes is not silent under `--track`; the rendered WAV exists, is 24-bit at 44100 Hz, and its length is within the tail of `bars × 4 × 60 / tempo`; rendering again gives identical bytes.
- Deleting a command from the block or misnaming an ID in the batch file makes the harness fail (checked on an altered copy in a unit test of the harness).
- SKILL.md stays within 100 lines and links the reference; the reference stays within 200.
