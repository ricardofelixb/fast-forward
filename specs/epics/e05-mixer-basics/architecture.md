# e05 Mixer basics — shared design

Every story in this epic refers to this file. Section numbers are stable; stories cite them as §N.

## 1. Model (`ff-core`)

The project file stays `"format": "fast-forward"`, `"version": 2`. There are no old files to convert, so the
format changes in place, and the repo's migration rule forbids any reader for old data: no `.ffp` file exists on
the machine or in git, and e03 removed `default = "once"` on clip loops for the same reason. So every new mixer
field is **required**: no `#[serde(default)]`, no `Option` standing in for an absent key; a file missing one fails
to load with serde's `missing field` error. Every field is written on every save, in a fixed order, so
`ff state --json` stays deterministic. New projects (`ff project new`, `Project::new`) get the values in the
"new project" column below.

The story that adds a field also updates, in place, every fixture and inline test project that spells out a
project file, so the gate passes in that story. Today these are the inline project JSON in
`crates/ff-core/tests/file.rs`, `crates/ff-dsp/tests/{render.rs, effects.rs, factory_kit.rs}`,
`crates/ff-cli/tests/live_session.rs` (including its `next_id` object at line 124) and
`crates/ff-ui/tests/timeline_view.rs`; the implementer greps for `"volume_db"` and `"next_id"` under
`crates/*/tests` to catch any added since. `ff state --json` snapshots change with each field and are reviewed.

```text
field (all required)                              new project / new track      added by
Track   + pan: f64   -1.0 (left)..0.0..1.0 (right)  0.0                          e05s01
        + soloed: bool                              false                        e05s01
        + sends: Vec<Send>  in project return order;
                     a return with no send has no entry   []                     e05s03
Send    { return: String, level_db: f64 }   level_db in VOLUME (-60..=6)         e05s03
Return  { id: "r1", name, volume_db, pan, muted, effects: Vec<Block> }           e05s03
Project + returns: Vec<Arc<Return>>                 []                           e05s03
        + master: Master                            {0.0, true}                  e05s02
Master  { volume_db: f64 (VOLUME), limiter: bool }
NextId  + ret: u64 (serde name "return")            1                            e05s03
```

- Return IDs are `r` followed by digits (`ParamType::ReturnId`, error `expected an ID such as r1`), counted by
  `next_id.return` and never reused, like track and clip IDs.
- A return's `effects` are patch `Block`s (`crates/ff-core/src/patch.rs:48`) of track-scope kinds only (`drive`,
  `delay`, `reverb` in `crates/ff-core/src/blocks.rs`), processed in list order. Their parameters and ranges are
  the block catalog's, so `ff blocks` documents them and `Effect::new` in `crates/ff-dsp/src/effects.rs` runs
  them unchanged.
- `normalize()` in `crates/ff-core/src/model/file.rs` checks: pan in `PAN` (-1..=1), send and master levels in
  `VOLUME`, every send names an existing return at most once, return IDs unique and below `next_id.return`,
  return effects of track scope with unique block IDs.
- `Project::audible(track) -> bool`: when any track is soloed, a track is audible exactly when it is soloed (solo
  wins over mute); otherwise when it is not muted. Returns are solo-safe: they keep playing while tracks are
  soloed and only their own mute silences them. The DSP, the `mixer` query and the window all call this one
  function.

## 2. Signal flow (`ff-dsp`)

```text
track:  patch output ─► × volume ─► pan ─► strip out ─┬─────────────────► master sum
                       (0 when !audible)              └─► × send level ─► return input
return: input ─► effects in order ─► × volume ─► pan ─► strip out ─────► master sum (0 when muted)
master: sum (+ audition) ─► × master volume ─► limiter (when on) ─► device / WAV / measure
click:  added after the master, live only (unchanged)
```

- **Pan law.** Constant power, normalised to unity at centre so every existing project renders sample for sample
  as before: θ = (pan + 1)·π/4, gain_left = √2·cos θ, gain_right = √2·sin θ. Centre is 0 dB on both sides, hard
  left is +3 dB left and silence right. The same two gains multiply the left and right channels of the strip's
  stereo signal (a balance control on stereo effects, true panning on the mono voice sum, which has L = R).
  `fn pan_gains(pan: f64) -> [f32; 2]` lives in `crates/ff-dsp/src/strip.rs` (new) and is the only pan code.
- **Strip gain.** A track's two output gains are `volume × pan_gains`, or `[0, 0]` when `!audible`. Live, they
  ramp over the existing 10 ms fade (`Ramp<2>`, was `Ramp<1>`), so solo, mute and pan changes do not click.
- **Sends.** Post-fader, post-pan: the send tap is the strip output, so muting or un-soloing a track also silences
  its sends. Per-track send gains are a preallocated `Box<[f32]>` with one slot per return, rebuilt off the audio
  thread on a layout change.
- **Returns.** `ReturnMixer` (new, `crates/ff-dsp/src/returns.rs`) owns a preallocated stereo input accumulator
  for the current frame and a chain of `Effect`s. Each frame: tracks sample, add `strip × send gain` into each
  return's input, then returns process and add to the master sum. One frame of processing, no added latency.
- **Master.** `Master` (new, `crates/ff-dsp/src/master.rs`) applies the master volume ramp and the limiter. The
  audition slot mixes into the master sum before the master volume, so auditions are limited too.
- **Limiter.** On in every new project (decision in `scope.yaml`). Sample-peak brickwall with
  a ceiling of -1.0 dBFS (the AGENTS.md target `peak_dbfs < -1`), 1 ms lookahead (sized for 96 kHz at
  construction, allocated once), a gain that reaches its target by the time the peak leaves the lookahead, and a
  100 ms exponential release. Below the ceiling the gain is exactly 1.0, so the signal is unchanged apart from the
  lookahead delay. Offline renders compensate that delay: `Render` runs the mixer `lookahead` extra frames and
  drops the first `lookahead` output frames, so `ff render` output stays aligned with the beat grid and identical
  to the pre-epic output for any project that stays under the ceiling. Live playback carries the 1 ms delay
  uncompensated.
- **Bypass identity.** With the limiter off, master volume 0 dB, every pan centred, no solo, no returns, the
  output equals the pre-epic output bit for bit. Each DSP story keeps a test of that.

## 3. Live engine (`ff-dsp/src/mixer.rs`, `ff-engine/src/live.rs`)

- `live_changes(before, after, rate)` keeps diffing snapshots off the audio thread and sends prebuilt `Change`s.
  e05 changes: `Change::Gain(usize, [f32; 2])` (was `f32`), recomputed for **every** track when any `soloed`,
  `muted`, `volume_db` or `pan` differs, since one solo changes the gain of the others;
  `Change::Sends(usize, Box<[f32]>)` for a track's send gains; `Change::Master { gain: f32, limiter: bool }`;
  `Change::ReturnGain(usize, [f32; 2])`; `Change::ReturnBlock(usize, usize, [f64; 6])` for an effect setting;
  `Change::Returns(ReturnLayout)` for a return added, removed or whose effect list changed, built like
  `Layout` with every `ReturnMixer` compiled before it is sent. Replaced data goes back through the existing
  `Retired` path and is dropped on the session thread.
- Toggling the limiter live cross-fades nothing: the limiter keeps running and the bypass switches its gain
  target to 1.0 over the release time, so turning it off never steps the level up.
- Meters: `MeterBank` (new, `crates/ff-dsp/src/meter.rs`), shared as `Arc<MeterBank>` between the audio callback
  and the session handle, created once with `METER_SLOTS = 256` strip slots plus the master. Each slot holds an
  `AtomicU32` strip key (track `n` → `n`, return `n` → `0x8000_0000 | n`, `0` = empty) and two `AtomicU32` levels
  (left and right peak, linear, `f32::to_bits`), plus master gain reduction in dB. The callback, once per buffer,
  stores for each strip `max(buffer peak, previous × decay)` with a 20 dB/s fall, using `Relaxed` stores and no
  read-modify-write. Readers decode slots by key, so a reading never names the wrong strip even across a layout
  change. Projects with more than 256 tracks and returns meter the first 256 (accepted limit of e05s05).

## 4. Commands (registry, CLI, socket, `:` prompt)

Every action is one registry command with JSON output, one undo step, and works on a file with `-p` and in a live
session. Errors use the existing `CommandError` shape (code, message, hint).

| Command | Kind | Reply | Story |
|---|---|---|---|
| `track pan <track> <pan>` | Edit | `{"command":"track pan"}` (`Outcome::Changed`, like `track volume`); text `Panned t1 to 30L.` | e05s01 |
| `track solo <track> [on\|off]` | Edit | `Outcome::Changed`, toggles like `track mute`; text `Soloed t1.` / `Unsoloed t1.` | e05s01 |
| `master volume <db>` | Edit | `Outcome::Changed`; text `Master at -3.0 dB.` | e05s02 |
| `master limiter [on\|off]` | Edit | `Outcome::Changed`, toggles; text `Limiter on.` / `Limiter off.` | e05s02 |
| `return add [name] [--effect KIND]` | Edit | `{"return":"r1"}` (`Outcome::Return`); text `Added return r1.` | e05s03 |
| `return remove <return>` | Edit | `Outcome::Changed`; removes the return and every send to it | e05s03 |
| `return volume\|pan <return> <value>`, `return mute <return> [on\|off]` | Edit | `Outcome::Changed` | e05s03 |
| `return effect add <return> <kind> [--id ID]` | Edit | `Outcome::Changed`; the block ID follows `block add`'s first free numbered ID rule | e05s03 |
| `return effect remove <return> <block>` | Edit | `Outcome::Changed` | e05s03 |
| `return effect set <return> <block.param> <value>` | Edit | `Outcome::Changed` | e05s03 |
| `send set <track> <return> <db>` | Edit | `Outcome::Changed`; text `Sent t1 to r1 at -6.0 dB.` | e05s03 |
| `send remove <track> <return>` | Edit | `Outcome::Changed` | e05s03 |
| `mixer` | Query | every strip's settings, §4.1 | e05s03 |
| `measure --return r1` | Query | the return's strip output | e05s05 |
| `meters` | Session (live only) | current meter levels, §4.2 | e05s05 |

- Pan values print as `C`, `30L`, `100R` (percent, rounded) in text; JSON carries the float.
- Error codes: `invalid_pan` ("pan must be from -1 to 1"), `unknown_return`, `duplicate_return`,
  `invalid_effect` ("returns take track effects: drive, delay, reverb"), `unknown_send`, `invalid_volume`
  (existing message), `unknown_block`, `duplicate_block` (existing patch-block errors reused).
- `track list --json` rows gain `pan`, `soloed`, `audible`; `ff measure` reports for the mix gain
  `limiter_reduction_db` (largest reduction in the range, `0.0` when the limiter is off or idle).

### 4.1 `ff mixer --json`

```json
{"master": {"volume_db": 0.0, "limiter": true},
 "tracks": [{"id": "t1", "name": "lead", "volume_db": -6.0, "pan": -0.3, "muted": false, "soloed": false,
             "audible": true, "sends": [{"return": "r1", "level_db": -12.0}]}],
 "returns": [{"id": "r1", "name": "verb", "volume_db": 0.0, "pan": 0.0, "muted": false,
              "effects": [{"id": "reverb1", "kind": "reverb", "params": {"mix": 1.0}}]}]}
```

### 4.2 `ff meters --json` (live session only)

```json
{"strips": [{"id": "t1", "peak_dbfs": -14.2, "left_dbfs": -14.2, "right_dbfs": -15.0}],
 "master": {"peak_dbfs": -3.1, "left_dbfs": -3.1, "right_dbfs": -3.4, "reduction_db": 0.0}}
```

Silent strips report `-inf` as JSON `null`. On `-p` the command fails with the existing Session-kind error from
`crates/ff-cli/src/route.rs:63` ("meters only works in a running app. Drop -p to use it live."). With `--no-audio` every level is `null`.

## 5. Window (`ff-ui`)

- The bottom drawer shows either the piano roll or the mixer. `X` (global) toggles the mixer in the drawer;
  opening the roll (Enter on a clip) replaces the mixer and `X` replaces the roll. The drawer keeps its height
  and its Alt+Up/Down resize.
- New module `crates/ff-ui/src/mixer_view.rs`. One strip per track in track order, then returns, then master
  pinned at the right edge. A strip, top to bottom: ID and name, a stereo meter with the peak in dB, the volume
  in dB, the pan (`C`, `30L`), `M` and `S` toggles (returns: `M` only), and one send row per return (`r1 -12.0`
  or `–`).
- New `Focus::Mixer`, reached by Tab when the mixer is open. In it: Left/Right choose a strip (choosing a track
  strip arms that track, as J/K does), Up/Down choose a control row, `-`/`=` step the chosen control (1 dB, or 10
  pan percent), `0` resets it (0 dB, centre; on a send row, `send remove`), `M` mute, `S` solo, `A` adds a return
  with a reverb.
- Mouse: drag a fader or send vertically, drag pan horizontally, click `M`/`S`, double-click resets, the wheel
  steps. A drag previews locally and sends one command on release, so a drag is one undo step.
- The transport bar shows a small master meter with gain reduction. The track list shows `S` beside `M` and the
  pan, and in track focus `S` solos and `[`/`]` pan by 10 percent.
- Every key's command appears in `keys::shortcut_commands()`, which the existing registry test checks.

## 6. Overlap with e04 (audio clips and a sampler)

e04 is planned in parallel and may land before or after e05. The shared code and how each side stays clear:

- `crates/ff-dsp/src/lib.rs` `TrackMixer::sample` and `Mixer::next_frame`: e04 adds audio sources to a track's
  pre-fader signal; e05 changes only what happens after `patch.sample` (gain, pan, sends) and after the track
  sum (returns, master). Whichever lands second keeps the other's source code and puts its own stage on the
  other side of the `strip.rs` boundary: anything a track produces goes through `strip.rs` before the sum.
- `crates/ff-dsp/src/mixer.rs` `Change`, `Layout`, `live_changes`: both epics add variants and diff arms. e05
  only appends variants and arms and keeps `Layout` itself unchanged except for the send-gain slice it rebuilds.
- `crates/ff-dsp/src/render.rs` `Render::build`, `next_frame` and the auto-end quiet check: e05 adds the
  limiter lookahead compensation and counts return effect tails (`pending()`) in the quiet check; e04's sample
  tails join the same check.
- `crates/ff-core/src/model.rs` `Project`, `Track`, `NextId` and `model/file.rs` `normalize()`: both add
  required fields under the same no-migration rule; neither bumps `VERSION`. The second lander adds its fields
  to the inline test projects the first one introduced, and rebases the struct literals in tests.
- `crates/ff-core/src/registry.rs`, `model/document.rs`, `crates/ff-cli/src/output.rs` and the command snapshots
  (`commands__commands_json.snap`, `commands__commands_text.snap`, `cli__help.snap`): both add commands;
  conflicts are textual and resolved by regenerating snapshots with `INSTA_UPDATE=always`.
- `crates/ff-ui/src/app.rs` drawer and focus: if e04 adds an audio-clip view to the drawer, the drawer content
  becomes a three-way choice; e05s06 keeps the content choice in one `DrawerContent` enum so that is one variant.
- `crates/ff-engine/tests/realtime.rs`: both extend the allocation test; keep both cases.
- e04's own plan (`specs/epics/e04-audio-clips-and-sampler/architecture.md` §9) agrees: its `AudioLane` replaces
  `patch.sample(frame)` as a track's source and feeds e05's strip, and it keeps format version 2.
  (e04's capsule was written with defaulted fields; the user is giving e04 the same required-field rule
  separately, so e05 does not edit it.) e04 adds
  `Render::with_audio(...)` and `Mixer::live_with(project, rate, pool)` entry points; whichever epic lands second
  makes the master, returns and meters apply through those too (they share `Mixer::at_rate`). e05 adds no field
  to `Status`: live meters are read through `SessionHandle::meters()`, so e04's `Status.missing_audio` does not
  conflict. e04's timeline keys avoid `X`, `S`, `0`, `[` and `]`, which e05 uses.
