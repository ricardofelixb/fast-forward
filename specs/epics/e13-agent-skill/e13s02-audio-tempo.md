# e13s02: Estimate the tempo of an audio file

## Requirements
ADDED: `ff audio tempo <file> [--near BPM]`, a query that works like `ff audio info`: with `-p`, in a live session, or with neither. It decodes the file, estimates a steady tempo and reports the first onset.

Why: a generated take plays at its original speed, so the skill must check the tempo the model actually produced. `ff audio info` gives only length. In the walk-through three Fantasi takes asked for 110, 120 and "house" came out at 110.0, 120 (with 60 scoring as high) and about 108.8 BPM; only an ad-hoc script could tell.

JSON reply:

```json
{"file":"take.mp3","seconds":60.0,"bpm":110.0,"confidence":0.82,"first_onset_s":0.012,"beats":110.0}
```

- `bpm` is rounded to 0.1 and searched from 60 to 200. `--near BPM` picks, among the estimate and its half and double, the one closest to that value, and narrows the search to within a third of it. Without `--near`, a tie between a tempo and its half or double goes to the one inside 80 to 160.
- `confidence` runs from 0 to 1: how much the chosen pulse stands above the other candidates. When no steady pulse is found (silence, a held pad, noise), `bpm`, `confidence` and `beats` are `null`, the command still succeeds, and the text output says `No steady pulse found.`
- `first_onset_s` is the time of the first transient, for `ff audio offset`; `null` for silence.
- `beats` is `seconds × bpm / 60`, so the reader can see whether the take is a whole number of bars.
- Text output: `take.mp3  110.0 BPM  confidence 0.82  first onset 0.012 s  110.0 beats`.

Method, in a new pure function in `ff-dsp` (`crates/ff-dsp/src/tempo.rs`): mono mix, energy envelope at a hop near 10 ms, half-wave rectified log difference as onset strength, then the autocorrelation at each candidate beat period summed over 1, 2 and 4 beats, read at fractional lags. This is the method the walk-through script used on the three takes. No new dependency.

Dependents and gaps. Same registry fan-out as `audio info` (`crates/ff-core/src/registry.rs` validate list, `crates/ff-core/src/model/document.rs:780`, `crates/ff-engine/src/query.rs` `handles`/`execute`, `crates/ff-cli/src/output.rs` `result`, `crates/ff-cli/src/route.rs` `absolute_file` and the no-session branch at `route.rs:90` that today names only `Command::AudioInfo`). Snapshots `commands__commands_text.snap`, `commands__commands_json.snap` and `cli__audio_help.snap` change. The existing fixtures under `crates/ff-engine/tests/fixtures` are tones with no pulse, so tests write their own click tracks with `hound`.

Accepted limits: one tempo per file, no tempo changes, swing or time signature. Resolution is 0.1 BPM, which is about 55 ms of drift over 60 s, so the skill tells the agent to loop short trimmed sections. The estimate is a check on a generated take, not a beat grid; nothing in the project reads it.

## 17. Acceptance
Tests named `tempo_estimate*` in `ff-dsp` and `audio_tempo*` in `crates/ff-cli/tests/audio.rs`. All audio is synthesized in the test.

- Click tracks of 30 s at 90, 110, 124.5 and 140 BPM, at 44100 and 48000 Hz, with a kick-and-hat pattern and a first onset 0.25 s in: `bpm` within 0.1, `first_onset_s` within 10 ms, `confidence` above 0.5.
- A 70 BPM track with `--near 140` reports 140; with `--near 70` reports 70.
- Silence and a held sine give `null` tempo and exit code 0.
- CLI: works with no session and no `-p`, with `-p`, and live from another working directory; a missing file fails with the existing media error and an empty stdout; `--near 0` is refused.
- JSON and text snapshots contain no absolute path.
