# e04 Audio clips and a sampler — shared design

This extends `specs/epics/e01-fast-forward-v1/architecture.md` and
`specs/epics/archive/e03-clips-and-timeline/architecture.md`. Everything there still holds: five crates
(`ff-core ← ff-dsp ← ff-engine ← ff-ui ← ff-cli`), every change through `Document::execute`, one registry, undo by
whole-project snapshot with `Arc` tracks, ticks inside and beats outside, one `Mixer` for offline and live, no
allocation on the audio thread. The reason for each choice is in `scope.yaml` under `decisions`. Stories cite the
sections below as §N; the numbers are stable.

## 1. Model (`ff-core`)

The project file stays `"format": "fast-forward"`, `"version": 2`. There are no old files to convert, so it
changes in place, and the repo's migration rule forbids any reader for old data: no `.ffp` file exists on the
machine or in git, and e03 removed `default = "once"` on clip loops for the same reason. So every new field is
**required**: no `#[serde(default)]`, and no `Option` that stands in for an absent key. A file missing one fails
to load with serde's ``missing field `NAME` `` error. Every field is written on every save, in a fixed order, so
`ff state --json` stays deterministic.

```text
field (all required)          written after   new track / clip               added by
Track  + kind: TrackKind      name            "notes" from `track add`,      e04s02
                                              "audio" from `track add --audio` or `audio import`
Clip   + audio: Option<AudioClip>  loops      null on every note clip;       e04s02
                                              an object on every clip of an audio track
AudioClip { file: String,       project-relative path, "/" separators, e.g. "audio/kick.wav"
            seconds: f64,       length of the file when imported, > 0
            offset: f64,        seconds into the file where each pass starts, 0 <= offset < seconds
            gain_db: f64 }      CLIP_GAIN = -60.0..=12.0; 0.0 on import
```

- `Clip.audio` is an `Option` in Rust but its key is required: it is written as `"audio": null` on note clips and
  read with `#[serde(deserialize_with = ...)]` (a helper that calls `Option::<AudioClip>::deserialize`). serde
  treats a plain `Option` field as `None` when its key is missing; with `deserialize_with` and no `default` a
  missing key is the ``missing field `audio` `` error. No `skip_serializing_if`.
- `Track.kind` has no serde default. `Project::new` and `track add` set it explicitly.
- The sampler (§5) adds no file field: its parameters live in the existing sparse `Block.params` map
  (`crates/ff-core/src/patch.rs:48`), where every block's unset parameter already reads its catalog default. That
  map is the patch data model, not a reader for old files.
- The story that adds a field (e04s02, for both) updates, in place, every fixture and inline test project that
  spells out a project file or a clip, so the gate passes in that story. Today these are: tracks in
  `crates/ff-core/tests/file.rs`, `crates/ff-dsp/tests/{render.rs, effects.rs, factory_kit.rs}`,
  `crates/ff-cli/tests/live_session.rs` and `crates/ff-ui/tests/timeline_view.rs` (they gain `"kind": "notes"`);
  clips in those files and in `crates/ff-core/tests/clip_loops.rs` and `crates/ff-ui/tests/piano_roll_view.rs:11`,
  `:13`, `:25` (they gain `"audio": null`). The implementer greps `"volume_db"` and `"loops"` under
  `crates/*/tests` to catch any added since; JSON that is a command reply (`clip list` rows in
  `crates/ff-cli/tests/clips.rs:66`) is not a project file. `ff state --json` snapshots change and are reviewed.
- e04s02 adds load tests in the style of `crates/ff-core/tests/clip_loops.rs:157`: a saved project with `kind`
  removed from a track fails with ``missing field `kind` ``, and with `audio` removed from a clip fails with
  ``missing field `audio` ``.

- An audio clip has no notes. `Clip::length`, `start`, `loops`, IDs, placement and overlap rules are the e03 ones.
- `TrackKind::Audio` tracks keep the `patch` field (`init`) so the file shape stays one shape; it is never used.
- `normalize()` in `crates/ff-core/src/model/file.rs` adds: a note track has no clip with `audio`; an audio track
  has only clips with `audio` and no notes; `file` is relative (no leading `/`, no `..` component, not empty,
  at most 255 bytes); `seconds > 0`; `offset` in `0..seconds`; `gain_db` in `CLIP_GAIN`.
- Kind guards, one error each, checked in `Project::apply` (`crates/ff-core/src/model/document.rs`):
  - `audio_track`: `clip add`, `note add`, `note set` moving into it, `note clear`, `track patch`, `track arm`
    and MIDI takes on an audio track. Message `t2 is an audio track; it holds audio clips.`, hint
    `Use a note track, or ff track add NAME for a new one.`
  - `note_track`: `audio import --track` onto a note track. Message `t1 is a note track; it holds note clips.`,
    hint `Use an audio track, or leave out --track to make one.`
  - `clip move`/`clip copy --track` to a track of the other kind fails with the destination's error above.
- The first track armed by default is the first note track; `first_track` in `crates/ff-engine/src/live.rs`
  skips audio tracks.

## 2. Files on disk

- The project folder is the `.ffp` file's parent. Imported files are copied to `<project folder>/audio/`.
- `prepare_import` (in `crates/ff-engine/src/media.rs`, §3) turns a user path into a stored reference:
  1. A file already inside the project folder is referenced in place by its relative path.
  2. Otherwise it is copied to `audio/<file name>`. If that name exists with the same bytes, the existing file is
     reused; with other bytes, `-2`, `-3`, … is added before the extension until a free or identical name is
     found.
  3. The file is decoded before anything is copied, so an unreadable file leaves no copy behind.
- The copy is not undone by `ff undo`, and a failed batch can leave a copied file. `audio/` is never cleaned.
- No project file yet (a session started without a file and never saved): `audio import` and `sample set` with
  a file fail with `project_unsaved`, message `the project has no file yet, so its audio has no folder.`, hint
  `Save it first: ff save song.ffp`.
- `ff save FILE` whose folder differs from the current project folder copies every referenced file (§6 list)
  that exists in the old folder to the same relative path in the new one, skipping identical files, before it
  writes the project. The reply gains `"copied": N`. A different file already at a target path fails the save
  with `audio_conflict` before anything is written.
- References are resolved against the project folder each time they are loaded, never stored absolute, and
  never printed absolute in snapshots.

## 3. Decoding and resampling (`ff-engine`)

New module `crates/ff-engine/src/media.rs` (with children in `media/` if it grows). ff-dsp never reads files.

| Format     | Extensions        | Crate (workspace dep) | Licence             |
|------------|-------------------|-----------------------|---------------------|
| WAV        | `.wav`            | `hound = "3.5"` (have)| Apache-2.0          |
| FLAC       | `.flac`           | `claxon = "0.4"`      | Apache-2.0          |
| MP3        | `.mp3`            | `nanomp3 = "0.2"`     | MIT OR Apache-2.0   |
| Ogg Vorbis | `.ogg`, `.oga`    | `lewton = "0.10"`     | MIT OR Apache-2.0   |
| Resampler  | —                 | `rubato = "5.1"`      | MIT OR Apache-2.0   |

- symphonia 0.6.1 was the first choice and is rejected: MPL-2.0 is not in `deny.toml`'s allow list.
- Checked on 2026-12-05 in a scratch copy of the repo with these four added to `ff-engine`: `cargo deny --locked
  check` gives `advisories ok, bans ok, licenses ok, sources ok`. New transitive crates: `nanomp3-core`, `ogg`
  0.8 (BSD-3-Clause), `byteorder`, `tinyvec`, `audioadapter*`, `audio-codec-algorithms`, `num-complex`,
  `num-integer`, `windowfunctions`, `visibility`; `realfft` is shared at 3.5. All are older than the three-day
  cooldown in `.cargo/config.toml`.
- Format by content sniffing first (`RIFF`/`WAVE`, `fLaC`, `OggS`, `ID3` or an MPEG frame sync), extension
  second. Anything else: `unsupported_audio` (`kick.aiff is not a WAV, FLAC, MP3 or Ogg Vorbis file.`).
- Types:

```rust
pub struct Pcm { pub rate: u32, pub frames: Box<[[f32; 2]]> }   // in ff-dsp (crates/ff-dsp/src/audio.rs), stereo
pub struct AudioInfo { format: &'static str, channels: u16, rate: u32, frames: u64, seconds: f64 }
pub fn probe(path: &Path) -> Result<AudioInfo, MediaError>;
pub fn decode(path: &Path) -> Result<Pcm, MediaError>;           // native rate
pub fn resample(pcm: &Pcm, rate: u32) -> Pcm;                    // rubato Fft, whole file, identity if equal
pub struct Peaks { per: usize, min_max: Box<[[i8; 2]]> }         // mono min/max per `per` native frames
```

- Mono is copied to both channels; stereo stays; more than two channels: `unsupported_audio`. Integer samples
  are scaled to -1..1. Missing source files: `audio_not_found`. Decode errors: `unreadable_audio` with the
  decoder's message. Files longer than 20 minutes at their own rate: `audio_too_long`.
- `AudioCache` (engine-owned, not on the audio thread): `BTreeMap<String, Entry>` keyed by the stored reference,
  holding the native `Pcm`, the peaks, the file's modification time and length, and resampled copies per rate.
  A reference is reloaded when its file's time or length changes. Decode happens on the session thread (import,
  load, edit), never in the callback.

## 4. Playback (`ff-dsp`, `ff-engine`)

- `pub struct AudioPool(BTreeMap<String, Arc<Pcm>>)` in `crates/ff-dsp/src/audio.rs`: decoded audio at one rate.
  A reference absent from the pool is missing and plays silence. ff-engine builds it from the `AudioCache`.
- The note-only entry points keep their signatures and use an empty pool, so the ~35 existing callers in tests
  do not change: `ff_dsp::render`, `Render::new`, `Render::range`, `Render::track_range`, `Mixer::new`,
  `Mixer::live`. New entry points take the pool: `Render::with_audio(project, pool, track: Option<&str>, from,
  to, tail, rate) -> Result<Self, CommandError>` and `Mixer::live_with(project, rate, pool)`; the old ones call
  them with `&AudioPool::default()`. `live_changes(before, after, rate, pool)` and `graph::build(patch, rate,
  pool)` gain the parameter outright (two and three callers). ff-engine always uses the pool forms.
- An audio track's `TrackMixer` has an `AudioLane` instead of note events: one `Pass { start, end, pcm:
  Arc<Pcm>, offset_frame, gain }` per clip pass in time order, at the mixer rate. Pass `p` of a clip plays file
  frames `offset .. offset + (end - start)`; frames past the file's end are silence. Each pass fades in and out
  over 64 frames to avoid clicks. The lane output goes where `patch.sample(frame)` goes today, before the track
  gain, so e05's strip treats both track kinds alike.
- `TrackMixer::last_end` for an audio track is the end of its last clip, so `ff render` without `--to` includes
  every audio clip, and the automatic tail check treats the lane as quiet after it.
- Live: `live_changes` sends `Change::Audio(index, Box<AudioLane>)` when an audio track's clips change or the
  pool entry of one of its files changes; the replaced lane goes back through `Retired`, so the callback drops no
  `Arc<Pcm>`. Seeking repositions the lane by binary search over passes; nothing is allocated.
- `LiveEngine::update(project)` first syncs the `AudioCache` (decoding new references at the device rate), then
  diffs with the pool. `Render` in `query.rs` builds a pool at the render rate.
- Missing at render time: `ff render` and `ff measure` check the pool before rendering and fail with
  `missing_audio`: `missing audio: audio/kick.wav (c3), audio/hat.wav (drums.hat).`, hint
  `Put the files back or import them again; ff audio list shows every file.`

## 5. Sampler (`ff-core`, `ff-dsp`)

- New voice block `sampler`, scope `voice`, inputs none, output `out`. Parameters:

| Param    | Type                                   | Default   | Meaning                                         |
|----------|----------------------------------------|-----------|-------------------------------------------------|
| `sample` | `BlockParamType::Sample` (new, text)   | `""`      | Project-relative file, `factory:<name>`, or empty (silence) |
| `mode`   | Choice `pitched`, `drum`               | `pitched` | How notes map to the sample                     |
| `key`    | Integer 0–127                          | 60 (C4)   | Pitched: the note that plays the sample unchanged. Drum: the only note that plays it |

- Pitched: playback step `2^((midi - key) / 12)` frames of the pool copy per output frame, linear
  interpolation, one shot from the start, stereo summed to mono at half each. After the sample ends the block
  outputs 0. Note-off does nothing to the sampler; an `env`/`amp` shapes it like any oscillator.
- Drum: outputs only when `midi == key`, at step 1. Its `release()` is the sample's length in frames, so the
  voice lives until the sample ends whatever the note length, and the patch's `fade` stays off.
- `BlockDsp` stays `Copy`: the block holds an index into `CompiledPatch::samples: Vec<Arc<Pcm>>`, filled by
  `graph::build(patch, rate, pool)`. `NoteFrame` (or `Voice::sample`) gives the block a read-only slice of them.
- `set_param` on `sample` accepts `""`, `factory:<name>` for a name in `ff_core::FACTORY_SAMPLES`, or a relative
  path as in §1. A change of `sample` rebuilds the patch (`Change::Patch`); `mode` and `key` go through the
  existing `Change::Block` settings ramp.
- `ff sample set PATCH BLOCK FILE|factory:NAME` is an edit prepared like `audio import` (§2) and then sets the
  parameter. `block set PATCH BLOCK.sample VALUE` also works and does not copy.
- Factory samples: `samples/{kick,rim,snare,clap,closed-hat,low-tom,open-hat,high-tom}.wav` at the repo root,
  stereo 16-bit 48 kHz as `ff render --bits 16 --rate 48000` writes them, each at most 0.6 s (about 115 KB),
  embedded in ff-engine with `include_bytes!` and decoded once. Their names are in `ff_core::FACTORY_SAMPLES`.
  `tools/factory-samples.sh` regenerates them with `ff` itself: a temporary project per sound, one patch built
  from `osc`, `noise`, `filter`, `env` and `amp` blocks with `ff` commands, one note, `ff render --to <length>
  --tail 0`. Its output is committed; the script is not part of the gate.
- Factory patch `patches/drums.json`: eight drum-mode samplers on General MIDI keys — kick 36 (C2), rim 37,
  snare 38 (D2), clap 39, closed hat 42, low tom 45, open hat 46, high tom 50 — all into one `amp` whose `cv`
  takes `note.vel`.

## 6. Missing files and `ff audio list`

- References come from audio clips (`file`, used by clip IDs) and sampler blocks (`sample`, used by
  `patch.block`, factory references excluded) of the project's own patches and of factory patches used by a
  track.
- `ff audio list [--json]` (query, works with `-p` and live): one row per reference in sorted order:
  `{"file": "audio/kick.wav", "status": "ok" | "missing" | "unreadable", "seconds": 1.5 | null, "used_by":
  ["c3", "drums.hat"]}`. Text: `audio/kick.wav  ok  1.5 s  c3, drums.hat`.
- `clip list --json` rows for audio clips add `"file"`, `"offset"`, `"gain_db"`, `"missing": bool` and keep
  `"notes": 0`; `track list --json` rows add `"kind"`.
- `ff status --json` gains `"missing_audio": ["audio/kick.wav"]` (sorted, empty when none). The window's status
  line shows `missing audio: 1 file` when it is not empty.
- Loading a project never fails because of audio. Live playback plays silence for missing references.

## 7. Commands

| Command | Kind | Reply | Story |
|---------|------|-------|-------|
| `audio info <file>` | Query | `{"file","format","channels","rate","frames","seconds"}` | e04s01 |
| `track add [name] [--patch P] [--audio]` | Edit | `{"track"}` | e04s02 |
| `audio import <file> [--track T] [--start B] [--length B]` | Edit (prepared) | `{"track","clip","file","seconds"}` | e04s03 |
| `audio offset <clip> <seconds>` | Edit | `Changed` | e04s05 |
| `audio gain <clip> <db>` | Edit | `Changed` | e04s05 |
| `audio list` | Query | `{"files":[…]}` | e04s05 |
| `sample set <patch> <block> <file>` | Edit (prepared) | `{"patch","block","sample"}` | e04s07 |

- "Prepared" edits pass through `media::prepare(&mut Command, project_dir: Option<&Path>, tempo: f64)` before
  `Document::execute`, in `Session::execute` (single and batch) and in `route::headless` in
  `crates/ff-cli/src/route.rs` (single and batch). It decodes, copies (§2), rewrites `file` to the stored
  reference, and for `audio import` fills `seconds` (a param of the command, not shown in the help: "filled in
  by ff") and `length` when absent (`seconds × tempo / 60` beats, rounded up to a whole tick). Core rejects an
  unprepared `audio import` (no `seconds`) with `invalid_command`.
- Without `--track`, `audio import` adds an audio track named after the file stem and puts the clip on it, in
  one undo step. Default `--start` is 0.
- `absolute_file` in `crates/ff-cli/src/route.rs` makes `audio info`, `audio import` and `sample set` file
  arguments absolute before they leave the client, like `patch import`.

## 8. Window (`ff-ui`)

- Timeline: an audio clip is drawn with its waveform (min/max lines from `Peaks`, scaled by clip gain, repeated
  per pass from the offset) and its file stem as the label. A missing file draws the clip hatched with the
  label `missing`. Waveform peaks come from `SessionHandle::peaks(file) -> Option<Arc<Peaks>>`.
- Keys (timeline focus, on the selected clip or track): `Shift+A` adds an audio track; `O` opens the prompt
  with `audio import --track <selected audio track> --start <bar cursor beat> `; `G` opens the prompt with
  `audio gain <clip> <current gain>`; `Alt+Shift+Left/Right` moves an audio clip's left edge by one bar,
  changing start, length and offset in one batch. Existing keys (`Shift+arrows`, `D`, `,`/`.`, `Alt+arrows`,
  `Delete`) work on audio clips. `Enter` on an audio clip does not open the piano roll; it shows the status
  message `c3 is an audio clip.`
- Mouse: dropping files onto a lane imports them at the bar under the pointer (onto that track if it is an
  audio track, otherwise onto new audio tracks); dragging an audio clip's left edge trims its start;
  `Ctrl+wheel` over an audio clip steps its gain by 1 dB. A drag is one undo step.
- Patch panel: a `sample` row shows the file stem or `factory:kick`, `missing` in the theme's error colour when
  missing; `Enter` on it opens the prompt `sample set <patch> <block> `; dropping a file on the panel sets the
  sample of the selected sampler block.
- Every key's command appears in `keys::shortcut_commands()`, which the registry test checks.
- Keys chosen to stay clear of e05, which uses `X`, `S`, `0` and `[`/`]` (track focus).

## 9. Overlap with e05 (mixer basics)

e05 is planned in parallel and may land first. See also `specs/epics/e05-mixer-basics/architecture.md` §6.

- `crates/ff-dsp/src/lib.rs` `TrackMixer` and `Mixer::next_frame`: e04 adds the `AudioLane` as a second
  *source* of a track's signal, at the place of `patch.sample(frame)`. e05 changes what follows (gain, pan,
  sends, master). Whichever lands second keeps the other's stage: the lane output joins the patch output before
  e05's `strip.rs`.
- `crates/ff-dsp/src/mixer.rs` `Change`, `Layout`, `live_changes`: e04 appends `Change::Audio` and a `pool`
  parameter; e05 appends its own variants and changes `Change::Gain`. Both only append arms.
- `crates/ff-dsp/src/render.rs` `Render::build` and the quiet check: e04 adds the pool parameter and audio clip
  ends to `last_end`; e05 adds limiter lookahead and return tails. Independent lines.
- `crates/ff-core/src/model.rs` `Project`, `Track`, `NextId`, `model/clip.rs` `Clip` and `model/file.rs`
  `normalize()`: both add required fields under the same no-migration rule (§1 here, §1 in e05's): no serde
  default, written on every save. e04 adds `Track.kind` and `Clip.audio`; e05 adds `Track.pan`, `soloed`,
  `sends`, `Project.returns`, `master` and `NextId.return`. Neither bumps `VERSION`. Whichever epic lands second
  adds its fields to the inline test projects the first one introduced (for e04: `crates/ff-core/tests/
  audio_clips.rs` and the projects e04s03–e04s09 write by hand; for e05: the projects its stories add), and
  rebases the struct literals in tests. If e05 lands first, e04s02 also writes `"kind"` and `"audio"` into the
  inline projects that already carry e05's fields; the grep for `"volume_db"` and `"loops"` (§1) finds them.
- `crates/ff-core/src/registry.rs`, `model/document.rs`, `crates/ff-cli/src/output.rs`, `crates/ff-engine/src/
  query.rs` (`track list` rows) and the snapshots `commands__commands_json.snap`, `commands__commands_text.snap`,
  `cli__help.snap`: textual conflicts, resolved by keeping both and regenerating snapshots with
  `INSTA_UPDATE=always`.
- `crates/ff-engine/src/session.rs` `Status`: e04 adds `missing_audio`, e05 adds meters. Both append fields.
- `crates/ff-engine/tests/realtime.rs`: both add allocation cases; keep both.
- `crates/ff-ui/src/keys.rs`, `app.rs`: e04 adds timeline keys and drop handling; e05 the mixer drawer and track
  focus keys. No shared key.

## 10. Testing

- Fixtures: `crates/ff-engine/tests/fixtures/tone-{mono.wav,stereo.flac,stereo.mp3,stereo.ogg}`: a 440 Hz
  tone, 0.5 s, 44.1 kHz, made once with ffmpeg (command in `crates/ff-engine/tests/fixtures/README.md`) and
  committed; each under 30 KB. WAV fixtures for other cases are written by tests with hound.
- Test projects written by hand in e04s03–e04s09 spell out every required field of §1 (and e05's, if it has
  landed): `"kind"` on each track and `"audio"` on each clip. No test relies on a missing key.
- Audio comparisons follow e01: compare two renders made in the same run (live against offline, one rate
  against another by RMS within tolerance), never stored audio.
- Window tests use `egui_kittest` like `crates/ff-ui/tests/timeline_mouse.rs`; dropped files are simulated with
  `RawInput::dropped_files`.
