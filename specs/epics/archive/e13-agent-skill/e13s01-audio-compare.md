# e13s01: Compare two audio files bar by bar

## Requirements
ADDED: `ff audio compare <a> <b> [--window BEATS] [--from BEAT]`, a query that needs a project (live or `-p`) and reads its tempo. It decodes both files with the existing decoders (`media::decode`: WAV including 32-bit float, FLAC, MP3, OGG), cuts them into windows of `--window` beats (default 4) starting at song beat `--from` (default 0, the beat the renders start at), and reports where they differ.

Why: the walk-through changed bar 9 of a 16-bar song and had no `ff` way to see which bars of the new render moved. `ff measure` gives one number per range and takes about 1.5 s per call, Python's `wave` cannot open the default 32-bit float WAV, and `sox`, `ffmpeg` and `python3` cannot be assumed on the user's machine.

JSON reply:

```json
{"a":"before.wav","b":"after.wav","rate":48000,"tempo":124.0,"window":4.0,
 "seconds_a":32.9,"seconds_b":32.9,"identical":false,"windows":17,
 "changed":[{"from":32.0,"to":36.0,"a_rms_dbfs":-18.2,"b_rms_dbfs":-21.9,
             "level_change_db":-3.7,"residual_dbfs":-19.0}]}
```

- `identical` is true only when both files have the same frame count and every decoded sample is equal.
- `changed` lists every window with at least one unequal sample, in song order. A window with all samples equal is left out. `windows` is the number of windows compared, so `windows - changed.len()` windows are sample-identical.
- `a_rms_dbfs` and `b_rms_dbfs` are each side's RMS over both channels, `null` for digital silence. `level_change_db` is b minus a, `null` when either side is silent. `residual_dbfs` is the RMS of `b - a`.
- The shorter file is padded with silence, so a longer tail shows as changed windows at the end. The last window may be shorter than `--window`; its `to` is the true end in beats.
- Levels are rounded to 0.01 dB. `a` and `b` are the file names without their folders, as `ff audio info` prints `file`.
- Text output: `The files are identical.` or one line per changed window, `32–36  level −3.7 dB  residual −19.0 dBFS`, then `1 of 17 windows changed.`

Errors, each with a hint, no partial output: different sample rates (`compare_mismatch`, hint: render both with the same `--rate`), an unreadable or unsupported file (the existing media errors), `--window` not above zero, negative `--from`.

The tool reports numbers and makes no judgement. Two renders of the same notes can differ sample by sample while `level_change_db` stays within about 0.1 dB, because `crates/ff-dsp/src/voice.rs:57-58` seeds noise from the note ID and copied notes get new IDs (seen in the walk-through: residual up to 0.30 full scale on the drum bars after `ff clip copy`, level change 0.02 to 0.03 dB). Reporting both numbers lets the reader tell a re-seeded noise burst from a real change. e13s10 teaches how to read them.

Put the window math in a new pure function in `ff-dsp` (`crates/ff-dsp/src/compare.rs`), next to `crates/ff-dsp/src/measure.rs`. No new dependency.

Dependents and gaps. A new registry entry touches every exhaustive match on `Command`: `crates/ff-core/src/registry.rs` (the `validate` list near line 1093), `crates/ff-core/src/model/document.rs:780` (non-edit list), `crates/ff-engine/src/query.rs` (`handles` and `execute`), `crates/ff-cli/src/output.rs` (`result`), and `crates/ff-cli/src/route.rs` `absolute_file`, which today makes one `file` field absolute and must do so for both paths, since a live session resolves paths in the server's working directory. `crates/ff-core/tests/registry.rs` parses every example; `crates/ff-cli/tests/commands.rs` snapshots the catalog, so `commands__commands_text.snap`, `commands__commands_json.snap` and `cli__audio_help.snap` change and are accepted in this pull request. Nothing today tests a query with two file arguments over IPC; cover it with a live case.

Accepted limits: one tempo for the whole file, taken from the project as it is now, so a tempo change between the two renders makes the windows meaningless (the skill says so). Whole files are decoded into memory, within the existing import length limit. No per-track comparison: `ff render` has no stems, and `ff measure --track` covers that.

## 17. Acceptance
Tests named `compare_windows*` in `ff-dsp` and `audio_compare*` in `crates/ff-cli/tests/audio.rs`.

- `ff-dsp`: equal buffers give no changed windows; a change confined to one window is reported only there with the expected residual; an uneven last window and unequal lengths are handled; silence gives `null` levels.
- CLI on disk: render a small project twice and compare, `identical` is true. Change the notes of one bar, render again, compare: exactly that bar and any bar its tail reaches are listed. Compare a 24-bit render with a 32-bit float render of the same project: not identical, residual below −100 dBFS.
- CLI live (`ff serve --no-audio --no-midi`, private `XDG_RUNTIME_DIR`): relative paths given from another working directory resolve from the caller's directory.
- Errors: a 44100 Hz file against a 48000 Hz file, a missing file and `--window 0` fail with exit code 1, a stable code and an empty stdout.
- JSON and text snapshots contain no absolute path.
