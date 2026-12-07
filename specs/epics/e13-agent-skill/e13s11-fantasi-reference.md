# e13s11: Teach optional Fantasi takes

## Requirements
ADDED: the hand-written reference `crates/ff-cli/skill/references/fantasi.md`, linked from SKILL.md. Fantasi is a separate program that generates audio with a local model. The skill may use it when it is there; `fast-forward` never calls it, links it or checks for it, and no test needs it.

What the reference teaches:

- When. Build natively by default: notes, kits and patches stay editable. Ask Fantasi for a loop or texture the blocks and kits cannot make, or when the user asks for one.
- Limits, to tell the user before generating. A take is audio, not notes: it cannot be re-voiced or re-written, only placed, trimmed, looped, turned up or down, and replaced. It plays at its original speed, so the tempo has to be in the prompt and checked afterwards. The model decides the content; a retry gives a different take.
- Detecting it. `command -v fantasi`. Missing: say so and build natively. Never install it.
- Models. Never start, install or switch a model. When Fantasi prints `Error: no music model is running` or a line suggesting an `omarchy models …` command, show that text to the user as it is and wait.
- Generating. Put the project tempo, the bar count and "loop" in the prompt and ask for a length that is a whole number of bars (`bars × 4 × 60 / tempo` seconds): `fantasi generate "110 BPM tech house drum loop, 8 bars" --music --instrumental --seconds 18 --json` prints `{"path": "…mp3"}`. For other options read `fantasi skill`; this reference does not repeat them.
- Checking the take. `fast-forward audio info TAKE --json` for the length. `fast-forward audio tempo TAKE --near 110 --json` for `bpm`, `confidence` and `first_onset_s`. Off by more than about 0.5 BPM, or `bpm` null: generate again or tell the user; do not place it and hope. Drift is `length × error / tempo`: a 0.1 BPM error over 60 s at 110 BPM is about 55 ms.
- One copy, in the project. The project must be saved first (an unsaved live session refuses imports).
  1. `mkdir -p audio` beside the `.ffp` and `mv` the take there.
  2. `fast-forward audio import audio/NAME.mp3 --track t2 --start 0 --json`. A file already inside the project folder is referenced in place, so no second copy is made.
  3. Remove the poster Fantasi wrote for the take, `~/Pictures/Generated/STEM.png`; it would point at a file that is gone.
  Do this only for a take your own `fantasi generate` call returned. A file the user gave you is theirs: import it from where it is (`fast-forward` copies it into `audio/`) and leave the original.
- Placing it. `fast-forward audio offset c5 SECONDS` with `first_onset_s` so the first hit lands on the beat, `fast-forward clip length` to a whole number of bars, `fast-forward clip loop` to repeat, `fast-forward audio gain` to sit it in the mix. Short loops repeated keep drift small; one long take accumulates it.
- A rejected take. `fast-forward clip remove c5` (or `fast-forward undo` live), then delete `audio/NAME.mp3` once `fast-forward audio list --json` no longer lists it, and do not `fast-forward redo` past that point: the clip would come back without its file.

Why move and not import then delete: `fast-forward audio import` copies a file from outside the project into `audio/` and leaves the original (`specs/epics/e04-audio-clips-and-sampler/e04s03-import-audio.md`), so importing from `~/Music/Generated` makes two copies until one is deleted. A file already under the project folder is used in place, checked for this plan: a take moved to `audio/` and imported with a relative path gave `"file":"audio/inplace.mp3"` and no second file. Moving first means there is one copy at every moment and nothing is deleted on the strength of an import having worked. Fantasi's own skill says to copy and not move images because the user browses that folder; the user chose one copy in the project for takes, and removing the poster keeps Fantasi's history from listing a take with no audio.

Evidence for the tempo advice, from three takes generated on this machine: "110" gave 110.0 BPM over 60.00 s, "120bpm" gave 120, and a prompt with no tempo gave about 108.8.

Worked example `<!-- run: place-take -->`: uses a click-track WAV the test writes at 110 BPM as the stand-in take, already moved into `audio/`. The block runs `fast-forward audio info`, `fast-forward audio tempo`, `fast-forward audio import`, `fast-forward clip length`, `fast-forward clip loop` and `fast-forward measure --track t2`. Blocks that call `fantasi`, `mv` or `rm` are plain `sh` examples without a run mark; the gate from e13s06 parses only their `fast-forward` lines.

Dependents and gaps. In-place import is tested in the engine (`crates/ff-engine/tests/media.rs`, `import_references_local_files_and_rounds_default_length_up`) and not through the CLI with a relative path, which is how the skill tells agents to call it; this story's run check covers that. `crates/ff-cli/tests/audio.rs` covers copy-on-import and the unsaved-session refusal. The reference depends on Fantasi's `--json` reply and error wording, which this repo cannot test; it tells the agent to read `fantasi skill` and to pass errors on unchanged, so a wording change does not break the instructions.

Accepted limits: nothing here runs Fantasi or a model, so the generate step is documented and unchecked. No time-stretch: a take at the wrong tempo is replaced, not fixed. `fast-forward undo` of an import leaves the file in `audio/`. Removing the poster deletes a user-visible file in `~/Pictures/Generated`; the reference limits it to takes the agent generated itself in this conversation.

## 17. Acceptance
Tests named `skill_fantasi*`, plus `skill_gate*` and `skill_print*`. No test starts `fantasi`, touches `~/Music` or `~/Pictures`, or needs a model.

- `fast-forward skill --reference fantasi` prints the reference with sections for when, limits, detecting, models, generating, checking, one copy, placing and a rejected take. It contains "never start" and "never install" rules for models and no `omarchy models` command of its own.
- `run: place-take` runs clean with `HOME` set to a temporary folder. Afterwards: the import reply's `file` is `audio/NAME.wav`; the project folder holds exactly one audio file; `fast-forward audio tempo` reported 110 within 0.5; `fast-forward measure --track t2` is not silent; the clip's length is a whole number of bars.
- The test then follows the rejected-take steps: after `fast-forward clip remove`, `fast-forward audio list --json` does not list the file.
- Fast Forward does not depend on Fantasi: no file under any crate's `src/` contains the word, in any letter case, except `crates/ff-cli/src/skill.rs`, where it may appear only as the bundled reference's name and path. Today no file under `crates/` contains it.
