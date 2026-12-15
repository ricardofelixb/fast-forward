# Fast Forward command reference
## Sessions, files and project inspection
@ project new
@ open
@ serve
@ save
@ batch
@ undo
@ redo
@ tempo set
@ status
@ state
@ track list
@ clip list
@ note list
@ commands
@ skill
@ skill install
## Tracks
Track IDs follow position (`t1`, `t2`, …). `track move` takes a one-based final position; `track add --position` inserts there. Read the track list again after moving, adding, or removing a track. Older songs can have gaps until the first order edit. In a batch, each line uses the IDs left by the preceding lines. `track list --json` shows each note track's `patch`: a catalog reference string or an object with `clap_id`. Audio tracks omit `patch`. Use `plugin list --kind instrument --json` to find the ID for `track plugin`, and `track patch` to switch back. You can change or restore the assignment during playback. With audio enabled, `play` plays scheduled CLAP notes, and MIDI input plays the armed CLAP track even when stopped. `play` and `record` warn on stderr (text) or in `warnings` (JSON) when a CLAP track that would sound or drive a compressor detector is unavailable. They also warn if an active CLAP insert fails on an audible track. The assignment stays saved and other tracks still play. `status --json` reports `plugin_errors` keyed by current track ID for instruments or effect ID for inserts and return effects. `render` and `measure` refuse to run if they need a missing CLAP instrument or effect.
@ track add
@ track rename
@ track patch
@ track plugin
@ track move
@ track remove
## Clips and notes
In the timeline, Shift+click adds or removes clips from the selection. Ctrl+C copies, Ctrl+X cuts, and Ctrl+V pastes at the playhead on the selected track, keeping gaps in time and between tracks. Destination tracks must match the copied clip kinds. Ctrl+D duplicates a clip after its span; Alt+drag duplicates at the drop point. Ctrl+E splits selected clips that strictly contain the playhead in one undo step. `clip split c1 8 --json` returns `left` (the original ID) and `right` (a new ID). Split halves retain the original mute state. 0 toggles mute on selected clips. `clip mute c1 on` disables playback without changing content; use `off` to enable or omit the setting to toggle. `clip list --json` shows `muted`; `state --json` adds `"muted": true` only to muted clips. Ctrl snaps clip drags and automation point edits to beats. Plain C toggles the click.
@ clip add
@ clip move
@ clip copy
@ clip split
@ clip mute
@ clip length
@ clip span
@ clip loop
@ clip remove
@ note add
@ note set
@ note copy
@ note quantize
@ note swing
@ note remove
@ note clear
## Scale and tuning
Set the song's scale without changing notes or audio. `state --json` includes `scale` only when set. `scale set` lists its pitch classes from the root using sharps. Use `scale check --json` to find off-scale notes without editing them; it skips kits and ignores audio tracks. To snap notes, run `scale fix t1` for a whole track or `scale fix t1 n7 n9` for selected IDs. Ties snap down unless you pass `--round up`. Fixes affect every repeat of a clip. To fix several tracks in one undo step, batch one `scale fix` per flagged track.
@ scale set
@ scale clear
@ scale check
@ scale fix
Use `scale detect c1 --json` for the key and confidence of one clip or track. It reads stored notes or one pass of trimmed audio, not the rendered instrument or mix. Track detection excludes muted clips; you can still inspect them by ID. `scale report --json` lists kits and muted clips under `skipped`. `overall` estimates a song key from the played durations without counting track summaries twice. With a song scale set, `match` is `same`, `relative` (same pitch classes, different root), `near` (one changed degree), `clash`, or `unknown` if there is no reliable key. Note rows also count `off_scale` stored notes. Without a song scale, use `overall` to choose one.
@ scale detect
@ scale report
Use `audio scale FILE --json` without a project to estimate a file's major or minor key and tuning offset in cents from A4 = 440 Hz. The reply includes ranked alternatives and a 12-bin chroma histogram starting at C when spectral peaks are found. A `null` root means no reliable key was detected. Confidence measures the lead over keys with different notes, not a probability.
@ audio scale
Use `audio fundamental take.wav --json` for one settled pitch, without a project. Use `tune detect c3 --json` for one trimmed, pitch-shifted pass of an audio clip. For an empty or arranged native instrument track, `tune detect t1 --json` probes a dry C4 hit; on a kit track, pass `--pad C2` with the pad's receive note. The pad sounds at its mapped `probe_note`, which may differ from `pad`. Hosted instruments and note clips are not supported. Both commands are read-only. The reply identifies `file` or `target` and gives `hz`, the nearest sharp-spelled `note`, signed `cents` from that note, and `confidence` (periodicity and agreement, not a probability). If no pitch settles, `hz`, `note` and `cents` are `null` and `confidence` is 0. This is a pitch with an octave, not a song key.
@ audio fundamental
@ tune detect
Use `tune set t1 --pad C2 --to root` to tune the measured pitch of the pad that receives C2. Without `--to`, tune to the nearest octave of the song scale's root (ties go down). Use `--to D2` or a MIDI number for an exact octave, even without a scale. Use `tune set c3 --to D2` for fixed-duration clip tuning within ±1200 cents, or omit `--pad` on a track driven by a single sampler. Kit pads and samplers tune in semitones and can change sample playback speed. Copy factory or shared kits and patches with `kit new` or `patch new` and `--from`, then assign the copy with `track patch` before tuning. A local kit can forward to a factory patch because tuning the pad doesn't edit the patch. The reply identifies `target`, optional receive `pad`, `from_hz`, `to_note`, `delta_cents`, and the resulting `pitch_cents`, `pad_pitch` or `sampler_key`. An `already_tuned` result doesn't take an undo step. If no pitch settles, use `tune detect` to check the source.
@ tune set
Use `audio pitch c3 -2 --cents 15` to shift an audio clip down 185 cents without changing its speed or length. The total shift must stay within one octave in either direction. `audio pitch c3 0` clears it. Playback, render, measurement, spectrum and project key detection use the shifted audio. `clip list --json` includes `pitch_cents` only for shifted clips; `state --json` stores it on the clip's `audio` object. The timeline waveform still shows the source. A live edit on a long clip may take a few seconds while the old audio keeps playing.
@ audio pitch
Use `scale match c3` after setting the song scale to shift one audio clip's detected tonic to the song root and correct its tuning. This edit keeps the clip's speed and source mode: matching E major to D minor produces D major, not D minor. `--json` reports the source `detected` root and mode, `target_root`, `target_scale`, the relative `delta_cents` and the final `pitch_cents`. If the tonic already matches and tuning is within 5 cents, `already_matched` is true and there is no undo step. If the key is unclear or the result would exceed one octave, the clip stays unchanged. Use `audio pitch` to set the shift yourself. See [scale and tuning](scale.md) for worked examples.
@ scale match
## Sounds and kits
Find or audition sounds before assigning them. Use `factory:drums` for the factory kit, or `patch list --category drums --kind patch` to find individual hits. Copy a factory sound before editing it. Copies retain the source category in the song and library; sounds made from scratch have no category. Omit the filename in `patch export` or `kit export` to save to the personal library. Add `--as NAME` to name the library copy without renaming the project sound, or `--replace` to update an existing library copy. Find both with `patch list --origin library`, and inspect them with `patch show library:<name>` or `kit show library:<name>`. Pass a library ID to `track patch` or `track add --patch` to copy and assign the sound in one edit. `kit pad set` accepts personal patches, not kits. Both audition commands accept library IDs and leave the song unchanged. To permanently delete a personal sound, run `patch remove library:<name>` or `kit remove library:<name>` outside a batch. Songs that assigned it keep their copies. Factory sounds cannot be removed; project sounds can only be removed when unused. Use `--kind instrument` or `--kind effect` with `plugin list` to filter installed CLAP plugins. Each JSON row lists its declared `kinds`. A plugin can declare both. For `plugin show`, `plugin info`, and the `plugin param` and `plugin preset` commands, pass a track ID for its CLAP instrument or a CLAP effect ID from `track insert list` or `mixer`. Preset folder settings take a plugin ID, not a target. Use `target` as the JSON argument. `plugin show` and the parameter and preset commands still accept the old `track` key. Parameter and preset replies include `target`, `plugin` and either `track` for instruments and inserts or `return` for return effects. See [Installed CLAP effects](sound-and-mix.md#installed-clap-effects) for a worked insert and return example.
@ plugin list
@ plugin info
@ plugin param list
@ plugin param get
@ plugin param set
@ plugin preset list
@ plugin preset load
@ plugin preset folder set
@ plugin preset folder remove
@ plugin preset folder list
@ plugin show
@ patch list
@ patch show
@ patch audition
@ patch new
@ patch import
@ patch export
@ patch rename
@ patch remove
@ blocks
@ block add
@ block set
@ block remove
@ cable add
@ cable remove
@ sample set
@ kit list
@ kit show
@ kit export
@ kit import
@ kit audition
@ kit new
@ kit rename
@ kit pad set
@ kit pad remove
@ kit remove
## Mixer, inserts, returns and sends
@ mixer
@ track volume
@ track pan
@ track mute
@ track solo
@ track insert list
@ track insert add
@ track insert move
@ track insert bypass
@ track insert eq
@ track insert compressor
@ track insert remove
@ return add
@ return volume
@ return pan
@ return mute
@ return effect add
@ return effect bypass
@ return effect move
@ return effect set
@ return effect remove
@ send set
@ send remove
@ return remove
Effects on the master run in order before the limiter. `master effect add` takes the built-in `eq`, `compressor` or `drive`, a return effect like `delay`, or `clap --plugin ID`. `mixer --json` lists them under `master.effects`. Set built-in values with `master effect set eq1.low_gain -3` and CLAP values with `plugin param set`. Keep the master fader at 0 dB or below. With `--gain-db` alone the limiter stays on or off as it was; while off, its input gain is ignored.
@ master volume
@ master limiter
@ master effect add
@ master effect bypass
@ master effect move
@ master effect set
@ master effect remove
## Automation
Use automation when a mix or sound setting should change over the course of the song, including send levels and EQ band controls via targets like `send.r1` and `i1.band1.frequency`. See the [mix automation guide](mix-automation.md) for moves to make at section changes. `automation targets` lists visible, writable, automatable parameters for the track's CLAP instrument and inserts. Use `param:<id>`, `param:<name>`, or `param:<module/name>` in the edit commands and in `automation list <track> --target <control>`. For inserts, prefix the selector with the insert ID and a dot, as in `i1.param:Feedback`. CLAP insert rows in `automation targets --json` include an `insert` field with that ID. A digits-only selector is always an ID, and the song stores the ID. Use that ID to edit an existing lane without loading the plugin; name selectors require the plugin's parameter catalog. Points use plain parameter values, not formatted text; stepped parameters round to integers. A lane whose plugin assignment changes stays in the song and lists as `unresolved`.
@ automation targets
@ automation list
@ automation set
@ automation move
@ automation enable
@ automation remove
@ automation clear
## Audio files
`audio tempo FILE` estimates a file's BPM without editing the song. See [Audio clips and tempo](sound-and-mix.md#audio-clips-and-tempo) to set or clear a clip's source tempo. `clip list --json` and the clip's `audio` object in `state --json` include `source_tempo` only when set. `audio fade` applies beat lengths to the first and last loop passes. `audio crossfade` blends around an exact butt joint on the same track and uses the later clip's curve. A gap or muted neighbor leaves the stored crossfade inactive; check `crossfade_active` in `clip list --json`. Swing works on recorded clips with `audio swing` and on MIDI with `note swing`. Both take `--grid 1/8` or `--grid 1/16` and a 0 to 100 percent amount. Audio swing delays odd steps from the source offset on each pass without changing clip length or pitch. Set `--amount 0` to turn it off. `clip list --json` and the `audio` object in `state --json` include `swing` with `grid` and `amount` when set.
@ audio info
@ audio tempo
@ audio import
@ audio source-tempo
@ audio swing
@ audio list
@ audio offset
@ audio gain
@ audio fade
@ audio crossfade
@ generate
@ generate models
@ generate models-dir
## Listening, measuring and export
Mix section by section with `overview --json`; it renders the mix once and each audible track once. Use `seek` to move the playhead, `play` to start at its current position, and `stop` to pause in place. `meters --json` adds per-strip and master `chain_input` peaks plus `inserts` (`insert`, `peak`, `reduction_db`) alongside the strip peaks. Use `spectrum` instead of `measure` to pinpoint frequencies in 1/3-octave bands. `measure --json` and `audio measure --json` report `true_peak_dbtp`, `plr_db` (true peak minus LUFS) and `phase_correlation` beside the existing levels and `side_to_mid_db`. `low_phase_correlation` and `low_mono_loss_db` measure below 120 Hz; mono loss bottoms out at -120 dB for cancellation. `small_speaker` contains `survival_db` relative to stereo RMS and `upper_bass_db`, `low_mid_db`, `mid_db` and `presence_db` relative to simulated speaker RMS. Unavailable readings are `null`. See [Sound and mix](sound-and-mix.md#check-a-mix-against-a-reference) for how to use the readings. Use a `clash --json` range's `centre_hz` and `q` as `--frequency-hz` and `--q` when setting a cut with `track insert eq`.
@ play
@ seek
@ loop set
@ loop on
@ loop off
@ stop
@ meters
@ measure
@ spectrum
@ clash
@ overview
@ audio measure
@ audio compare
@ render
## Keyboard and capture
@ midi list
@ midi connect
@ midi rescan
@ input list
@ input select
@ input status
@ input off
@ track input
@ track arm
@ hum enable
@ hum status
@ hum disable
@ click on
@ click off
@ count-in on
@ count-in off
@ record
## App
@ launcher install
@ launcher remove
@ controller setup
@ controller status
@ audio buffer
@ quit
