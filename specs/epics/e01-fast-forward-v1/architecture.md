# Fast Forward v1 — architecture

Shared reference for every story in this capsule. A story spec wins where it is more specific.
Versions were read from crates.io on 2026-12-04. The toolchain is pinned to Rust 1.100.1 (see §6).

## 1. Crate layout

```
fast-forward/
├── Cargo.toml          workspace: members, shared dependency versions, lints, profiles
├── Cargo.lock          committed; every cargo command in the gate runs with --locked
├── rust-toolchain.toml the one pinned compiler
├── mise.toml · mise.lock   the pinned check tools, with checksums
├── rustfmt.toml · clippy.toml · deny.toml · typos.toml · .config/nextest.toml · .cargo/config.toml
├── tools/check.sh      the one gate: every check, run the same way by people, agents and CI
├── .github/workflows/ci.yml   runs tools/check.sh on every pull request
├── README.md           what it is, quick start, command cheat sheet
├── AGENTS.md           the rules for working in this repo, and how an agent drives `ff`
├── patches/            factory patches as JSON, embedded at build time
├── crates/
│   ├── ff-core/        project model, command API, registry, undo, project file
│   ├── ff-dsp/         sound blocks, patch compiler, voices, mixer, offline render, measurements
│   ├── ff-engine/      live session: document owner, socket server, audio out, MIDI in, transport, recorder
│   ├── ff-ui/          egui window: theme, transport bar, track list, command prompt, piano roll, patch panel
│   └── ff-cli/         the `ff` binary: clap built from the registry, routes to a file or the running app
└── specs/              Bigpowers capsules
```

Dependencies point one way: `ff-core ← ff-dsp ← ff-engine ← ff-ui ← ff-cli`.

| Crate | Owns | Never contains |
| --- | --- | --- |
| `ff-core` | `Project`, `Track`, `Note`, `Patch`, the block catalog (kinds, ports, parameter ranges), `Command`, `CommandSpec` registry, `Document` (execute, undo, redo, revision), JSON load and save | audio, devices, threads, UI, clap |
| `ff-dsp` | one DSP struct per block kind, patch → voice graph compiler, polyphony, track mixer, offline render to samples, measurements | file formats other than WAV, devices, project mutation |
| `ff-engine` | `Session` thread that owns the `Document`, `SessionHandle`, Unix socket server, cpal stream, midir input, transport, recorder, metronome | UI, argument parsing |
| `ff-ui` | everything drawn in the window, theme and font loading, file watching, key map | any way to change the project except `SessionHandle::execute` |
| `ff-cli` | argument parsing generated from the registry, routing (`-p FILE` or socket), text and JSON printing, end-to-end tests | business rules (they live in `ff-core`) |

Workspace settings: `resolver = "3"`, `edition = "2024"`, `rust-version = "1.100"` (equal to the pinned toolchain;
resolver 3 keeps cargo from picking crates that need a newer compiler), `publish = false`, no `license` field and
no licence file until the user picks one. Lints, the gate and CI are in §6; e01s01 sets them up before any feature
code. Profiles: `[profile.dev] opt-level = 1` and `[profile.dev.package."*"] opt-level = 3`, because unoptimized DSP
is too slow to test in real time. `ff-cli` has a default feature `ui` that pulls in `ff-ui`;
`--no-default-features` builds a headless `ff`. A module with children is `name.rs` beside `name/`, never
`name/mod.rs`.

## 2. Command API

One registry in `ff-core` is the only description of what Fast Forward can do. The CLI subcommands, the socket
protocol, the UI's actions and its `:` prompt, `ff commands`, and the MIDI recorder all go through it.

```rust
// ff-core (shape, not final code)
pub enum Command { TrackAdd { name: Option<String>, patch: Option<String> }, NoteAdd { .. }, /* one variant per command */ }
pub struct CommandSpec { pub name: &'static str,      // "note add"
                         pub kind: Kind,              // Edit | Session | Query
                         pub summary: &'static str,
                         pub params: &'static [ParamSpec],
                         pub example: &'static str }  // "ff note add t1 C4 0 1 --vel 90"
pub struct ParamSpec { pub name: &'static str, pub ty: ParamType, pub required: bool,
                       pub default: Option<&'static str>, pub help: &'static str }
pub struct Document { /* private */ }
impl Document {
    pub fn project(&self) -> &Project;                                   // read only
    pub fn execute(&mut self, cmd: Command) -> Result<Outcome, CommandError>;        // one undo step
    pub fn execute_batch(&mut self, cmds: Vec<Command>) -> Result<Outcome, CommandError>; // one undo step, all or nothing
    pub fn undo(&mut self) -> Result<Outcome, CommandError>;
    pub fn redo(&mut self) -> Result<Outcome, CommandError>;
    pub fn revision(&self) -> u64;
}
```

How the code enforces "everything is a command":

- `Project` and everything inside it has private fields and read-only accessors. The only public way to change a
  project is `Document::execute` and `Document::execute_batch`. `ff-ui` and `ff-cli` cannot compile a direct edit.
- `ff-ui` receives a `SessionHandle`, which exposes `execute(Command)`, `snapshot() -> Arc<Project>` and
  `status()`. It never sees `&mut Document`.
- A test walks the registry and fails when a `Command` variant has no `CommandSpec`, when a spec's `example` does
  not parse, or when a UI action names a command that is not in the registry.

Three kinds of command:

| Kind | Meaning | Undo | Examples |
| --- | --- | --- | --- |
| `edit` | changes the project | one undo step each | `note add`, `block set`, `tempo set`, `track mute` |
| `session` | acts on the running app or on files, not on project content | not undoable, listed as `"undoable": false` | `play`, `stop`, `record`, `save`, `undo`, `redo`, `render`, `midi connect` |
| `query` | reads | nothing to undo | `state`, `commands`, `blocks`, `measure`, `status`, `track list` |

Undo is by snapshot: a step keeps the project as it was before the command. Tracks and patches sit behind `Arc`, so
a step costs only the parts that changed, and the same `Arc<Project>` snapshots feed the UI and the audio compiler.

### Conventions

- Binary: `ff`. Shape: `ff <group> <command> [args] [--flags]`, the same group-then-command shape as
  `omarchy theme set <name>`. A few session commands are one word: `ff play`, `ff stop`, `ff save`, `ff undo`.
- Global flags: `-p, --project <FILE>` edits a project file headless (load, execute, save atomically).
  Without `-p` the command goes to the running app over `$XDG_RUNTIME_DIR/fast-forward/ff.sock`.
  `--json` prints machine output.
- Exit 0 on success, 1 on failure. Errors go to stderr and say what is wrong and what would work, for example
  `error: track "t9" does not exist. Tracks: t1 (lead), t2 (bass).` With `--json` the error is
  `{"error":{"code":"unknown_track","message":"…","hint":"…"}}` on stderr.
- Time is in beats (quarter notes, decimals allowed) everywhere a person or agent sees it, including the project
  file. Inside, time is integer ticks, 960 per beat.
- Pitch is a note name (`C4` = 60, `F#3`, `Bb2`) or a MIDI number 0–127. Velocity is 1–127, default 100.
- Volume is in dB, −60 to +6, default 0.
- Ids are short and never reused inside a project: tracks `t1`, notes `n1`. Patches and blocks use names
  (`pad`, `osc1`).
- Wire form, used by the socket and by `ff batch`: `{"cmd":"note add","args":{"track":"t1","pitch":"C4","start":0,"length":1}}`.
  Reply: `{"ok":true,"result":{…},"revision":12}` or `{"ok":false,"error":{…}}`.

### Commands in v1

```
# read
ff commands [--json]                      every command with its parameters, types, ranges, defaults, an example
ff blocks [--json]                        every block kind with its ports and parameters
ff state [--json]                         the whole project (JSON is the project file plus "revision")
ff track list | ff note list <track> | ff patch list | ff patch show <patch>
ff measure [--track T] [--from B] [--to B]  peak, RMS, loudness, brightness, clipping
ff status                                 transport, position, revision, unsaved changes, audio and MIDI devices
ff midi list

# edit (one undo step each)
ff tempo set <bpm>
ff loop set <start> <end> | ff loop on | ff loop off
ff track add [name] [--patch P] | ff track remove <t> | ff track rename <t> <name>
ff track volume <t> <db> | ff track mute <t> [on|off] | ff track patch <t> <patch>
ff note add <track> <pitch> <start> <length> [--vel N]
ff note set <note> [--pitch P] [--start B] [--length B] [--vel N]
ff note remove <note>... | ff note clear <track> [--from B] [--to B]
ff patch new <name> [--from <patch>] | ff patch remove <name> | ff patch rename <name> <new> | ff patch import <file>
ff block add <patch> <kind> [--id ID] | ff block remove <patch> <block>
ff block set <patch> <block>.<param> <value>
ff cable add <patch> <from> <to> [--amount A] | ff cable remove <patch> <from> <to>
ff batch                                  commands as JSON lines on stdin, applied as one undo step

# session
ff project new <file>
ff open [file] | ff serve [file] | ff quit [--force]      open and serve take --buffer N, --no-audio, --no-midi
ff launcher install | ff launcher remove                  the entry and icon for the Omarchy app launcher
ff save [file] | ff undo | ff redo
ff play | ff stop | ff seek <beat> | ff record | ff click on|off
ff track arm <t>
ff render <out.wav> [--from B] [--to B] [--tail S] [--rate HZ] [--bits 16|24|32f]
ff patch export <patch> <file>
ff midi connect <port> | ff midi rescan
```

"Warm pad" for an agent is roughly:

```
ff patch new pad --from init
ff block set pad osc1.wave saw
ff block add pad osc --id osc2
ff block set pad osc2.detune 9
ff cable add pad osc2.out filter1.in
ff block set pad filter1.cutoff 900
ff block set pad env1.attack 0.6
ff block set pad env1.release 1.8
ff track patch t1 pad
ff measure --track t1 --json        # check brightness and level
```

"Darker" is `ff block set pad filter1.cutoff 500`, then `ff measure` to confirm `centroid_hz` went down.

## 3. Foundations

Cadenza (GPL-3.0, egui 0.36 + cpal 0.18 + midir + clack-host) and Synkopa (AGPL, Tauri + cpal + interprocess) were
read for architecture ideas only. No code was copied. Each pick below was compared again on fit, maintenance, Linux
and Wayland support, and leanness.

### GUI toolkit

Judged on a sharp-cornered, theme-driven, almost-TUI look and a custom piano roll. Build numbers are from
"The Rust desktop GUI ecosystem, measured" (revised 2026-08-30).

| Option | Version, last release | Licence | Fit for this app | Lean (clean build, crates) | Verdict |
| --- | --- | --- | --- | --- | --- |
| **egui + eframe** | 0.38.0, 2026-12-01 | MIT OR Apache-2.0 | Immediate-mode `Painter` draws the piano roll directly; every colour, corner radius and font is plain data in `Style`; Wayland and wgpu by default; `egui_kittest` drives the UI headless | 27 s, 156 crates | **Pick** |
| iced | 0.14.0, 2025-12-07 | MIT | `canvas` widget would work, custom themes work, but interactive custom widgets need more code in the Elm loop; no AccessKit; no release in a year | 22 s, 140 crates | Runner-up |
| slint | 1.19.1, 2026-11-24 | GPL-3.0-only or Slint royalty-free | Own DSL; custom drawing is path strings, weak for a dense note grid; licence terms narrow the free licence choice | 42 s, 302 crates | Rejected |
| vizia | 0.4.0, 2026-04-23 | MIT | CSS styling suits theming, but Skia (C++) build and about 1 k recent downloads make it a risk | 22 s, 128 crates | Rejected |
| gpui | 0.2.2, 2026-10-30 | Apache-2.0 | Fast, but pre-1.0 with "breaking changes between versions", no first-party widget set, a community fork exists because the crate lags Zed | 56 s, 391 crates | Rejected |
| xilem / masonry | 0.5.0, 2026-12-03 | Apache-2.0 | Alpha: its README says to expect breaking changes; few widgets | 28 s, 143 crates | Rejected |
| freya, floem, makepad, dioxus-native | 0.5.4, 0.2.0 (2024-11), 1.0.0 (2025-05), alpha | mixed | Skia fork, stale release, or alpha | — | Rejected |
| ratatui | 0.30.2 | MIT | A true terminal UI: the character grid is too coarse for dragging notes and for a smooth playhead | — | Rejected |

Why egui won: the piano roll is the hardest widget and immediate mode makes it a paint function plus input
handling; the almost-TUI look is a `Style` with zero corner radius, no shadows and one monospace font; the release
is three days old; the licence leaves the project's licence open. Its known cost, repainting while something
animates, measured 9.6 % CPU at 10 Hz against iced's 3.5 %, and egui repaints only on input or on request, so an
idle window costs nothing.

Verified details (egui 0.38.0 docs): `Visuals` has `window_corner_radius: CornerRadius`, `menu_corner_radius`,
`panel_fill: Color32`, `override_text_color: Option<Color32>`, `window_shadow`, `popup_shadow`. eframe features used:
`wgpu`, `wayland`, `x11`, `default_fonts`, `accesskit`.

### Audio output on PipeWire

| Option | Version | Fit | Lean | Verdict |
| --- | --- | --- | --- | --- |
| **cpal, `pipewire` feature** | 0.18.2, 2026-08-16, Apache-2.0 | 0.18.0 added "a new host for Linux and BSD via the native PipeWire API" and made the default host order "PipeWire > PulseAudio > ALSA"; a plain callback API; also runs on ALSA, macOS and Windows later | needs `libpipewire-0.3` and clang at build time (both present: 1.6.12, 23.1.5) | **Pick** |
| pipewire (pipewire-rs) directly | 0.10.1, MIT | Full control of node properties and latency | Low-level main loop and SPA buffer code, Linux only | Rejected: more code for the same result |
| jack | 0.14.0, MIT | Works through pipewire-jack, sample-accurate MIDI in the same callback | Depends on the JACK shim being installed and routed | Rejected: an extra layer |
| cpal on its ALSA host | 0.18.2 | cpal's README: with PipeWire running, the ALSA `default` device is held and opens fail with `DeviceBusy` | — | Fallback only |
| rodio, kira, tinyaudio | 0.23.0, 0.12.6, 2.0.0 | Playback layers for games and apps; a DAW needs the raw callback | — | Rejected |

Verified details (cpal 0.18.2 docs): `device.build_output_stream(config, data_callback, error_callback, None)`,
"Streams are always returned in a paused state, so we must call `Stream::play`". cpal's `master` renames this to
`start` in an unreleased 0.19, so pin `0.18`.

### MIDI input

| Option | Version | Fit | Lean | Verdict |
| --- | --- | --- | --- | --- |
| **midir** | 0.11.2, 2026-11-25, MIT | ALSA sequencer backend sees the UR28M (`Steinberg UR28M MIDI 1`, ALSA client 24); callback gives "a timestamp (in microseconds)" and "the actual bytes of the MIDI message" | small, needs `alsa` dev files (present: 1.2.16.1) | **Pick** |
| alsa (sequencer directly) | 0.12.1 | Adds hot-plug events through the announce port | Linux only, more code | Rejected for v1; the route to hot-plug later |
| jack MIDI | 0.14.0 | Sample-accurate | Needs the JACK shim | Rejected |
| pipewire MIDI ports | 0.10.1 | Native | Low-level | Rejected |
| wmidi, midi-msg, midi-types | — | Parse messages only; v1 needs note on and note off, which is ten lines | — | Not needed |

Known limit (midir README): "midir can't tell your app when a port is added, removed or renamed", so a keyboard
plugged in after start needs `ff midi rescan`.

### DSP building blocks

| Option | Version | Fit | Lean | Verdict |
| --- | --- | --- | --- | --- |
| **Own block kit in `ff-dsp`** | — | Each block declares its ports and parameter ranges for `ff blocks`; polyphony, parameter smoothing, bit-exact offline renders and a no-allocation audio thread are under our control; nine small blocks | no dependency | **Pick** |
| fundsp | 0.23.0, 2026-01-07, MIT OR Apache-2.0 | Rich oscillators, filters and reverbs, dynamic `Net` graph with a real-time backend; but its strength is compile-time graph notation, it has no voice management, and its parameters carry no metadata to list to an agent | medium | Rejected as the engine; a reference for algorithms |
| firewheel | 0.15.0, 2026-11-13 | Game audio graph, heading into Bevy; its README says it does not aim to be a DAW engine | large | Rejected |
| dasp, knyst, glicol_synth, twang | 2020, 2024, 2024, 2022 | Stale | — | Rejected |
| synfx-dsp | GPL-3.0-or-later | Good synth DSP | — | Rejected: the licence would bind the project |

### Project file format

| Option | Fit | Verdict |
| --- | --- | --- |
| **JSON, serde 1.0.229 + serde_json 1.0.154** | An agent reads it with no tool; the same serializer prints `ff state --json`, so file and state can never drift; `jq` works on it; diffs in git are readable with stable ordering; `format_version` allows migration | **Pick** |
| TOML (toml 1.2.3) | Pleasant for config, clumsy for thousands of notes in arrays of tables | Rejected (still used to read Omarchy's theme) |
| RON (0.12.3), KDL (6.7.1) | Readable, but agents and tools know them less, and they need a second serializer next to the JSON output | Rejected |
| SQLite (rusqlite 0.43.0) | Good for huge projects and crash safety; not readable, not diffable, heavy | Rejected |
| postcard or another binary format | Smallest and fastest; opaque to agents | Rejected |
| DAWproject (XML) | An exchange format between DAWs; cannot describe our patches | Deferred as an export target |

The file is `<name>.ffp`, pretty-printed UTF-8 JSON, written to a temporary file and renamed into place.

### Smaller picks

| Need | Pick | Why |
| --- | --- | --- |
| CLI parsing | clap 4.6.10, builder API | Subcommands are generated from the registry at run time, so the CLI cannot drift from `ff commands`; no derive macros needed |
| WAV writing and reading | hound 3.5.1 (Apache-2.0) | Small and stable; the WAV format does not move |
| Theme and font file watching | notify 9.0.0 (CC0-1.0) | inotify events, no polling; its docs give the rule we need: watch the parent directory non-recursively, because "a watch follows the file's inode, so replacing the file can stop notifications" |
| Reading `colors.toml` and `shell.toml` | toml 1.2.3 | — |
| Session thread → audio thread | rtrb 0.4.1 | Wait-free single-producer ring buffer, the usual choice for an audio callback |
| Loudness | ebur128 0.1.11 (MIT) | A tested EBU R128 implementation; `loudness_global` gives "global integrated loudness in LUFS" |
| Brightness (spectral centroid) | realfft 3.5.1 on rustfft 6.4.1 | — |
| App ↔ CLI link | `std::os::unix::net`, one JSON line per request | No dependency; `interprocess` 2.4.11 is the route if Windows ever matters |
| Errors | thiserror 2.0.21 in libraries, anyhow 1.0.105 in `ff-cli` | — |
| Tests | insta-cmd 0.7.0 with insta 1.49.0, tempfile 3.27.0, egui_kittest 0.38.0 | Run the real binary and snapshot what it prints (§6); drive the UI headless through AccessKit |

All picks are MIT, Apache-2.0 or CC0, so the project's own licence stays open. `deny.toml` (§6) enforces this
for the whole dependency tree on every pull request.

### MCP server: out of v1

The registry already gives each command a name, typed parameters and an example, so a later `ff mcp` is a thin
adapter (one tool per command, over stdio). It is not nearly free today: `rmcp` 3.12.1 brings tokio and an async
runtime into a codebase that otherwise has none, and the protocol surface needs its own tests. Agents that can run a
shell, which is every agent this app targets in v1, lose nothing: `ff commands --json` is their tool list.

## 4. Sound model

- A patch is data: `{ "name", "blocks": [{ "id", "kind", "params" }], "cables": [{ "from", "to", "amount"? }] }`.
- Voice blocks run once per sounding note (16 voices per track): `osc`, `noise`, `filter`, `env`, `lfo`, `amp`.
- Track blocks run once per track, after the voices are summed: `drive`, `delay`, `reverb`.
- An `osc` always follows the note's pitch and an `env` always follows the note's gate, so neither needs a cable.
- Built-in endpoints: source `note.vel` (0–1), sink `out.in`. An `amp.cv` input without a cable is 1.
- Several cables into one audio input are summed. A cable that would close a loop is refused.
- Factory patches (`init`, then the kit from e01s05) are built in and read-only; `ff patch new pad --from init`
  makes an editable copy that is stored in the project.
- A cable into an audio input carries sound. A cable into a parameter port (`filter1.cutoff`) modulates it by
  `amount`, in the unit the catalog states for that parameter (semitones for pitch and cutoff, plain units otherwise).
- Voices are mono, track effects output stereo, the mix is stereo at 48 000 Hz.
- Offline render and live playback call the same `Mixer::process`. The same project renders the same bytes on the
  same machine and build; across machines the maths library may differ in the last bit, so tests compare two
  renders made in one run and never a stored audio file or hash.

## 5. Threads in the running app

| Thread | Does | May block |
| --- | --- | --- |
| Session | owns the `Document`, executes commands in order, compiles changes for the audio thread | yes |
| Socket | accepts CLI connections, forwards requests to the session | yes |
| Audio (cpal callback) | `Mixer::process`; reads messages from an rtrb ring; never allocates, locks or does IO | no |
| MIDI (midir callback) | pushes note events into a ring for the audio thread, which plays them and passes them, stamped with the transport position, to the recorder on the session thread | no |
| UI (main thread) | draws snapshots, sends commands through `SessionHandle` | no slow work |
| Watcher | notify events for the theme, the font and the text size | yes |

## 6. Verification

e01s01 sets this up before any feature code, so every later story is written under it. Tool versions were read
from crates.io and each tool's documentation on 2026-12-04, and the whole set was run end to end on a scratch
workspace with Rust 1.100.1 before it was written down here.

One script, `tools/check.sh`, holds every check. People, agents and CI all run that script, so "passes locally"
and "passes in CI" mean the same thing. No arguments runs every step; `bash tools/check.sh clippy test` runs the
named ones. The steps, in order: `fmt`, `typos`, `unsafe`, `deny`, `shear`, `clippy`, `test`, `doc`.
(The script is not under `scripts/`, because the Bigpowers runner keeps its own untracked `scripts` link in the
working tree.)

| Tool or setting | Pick | Why | Rejected as noise |
| --- | --- | --- | --- |
| Toolchain | `rust-toolchain.toml`: `channel = "1.100.1"`, `profile = "minimal"`, `components = ["clippy", "rustfmt"]` | One compiler for every person, agent and CI run. Clippy gains lints with each release, so a floating `stable` breaks pull requests that touched nothing. A toolchain bump is a pull request of its own | Nightly; a floating `stable`; a toolchain action in CI (a second place that names the version: CI runs `rustup toolchain install`, which reads the file) |
| Check tools | `mise.toml` pins typos, cargo-deny, cargo-shear and cargo-nextest by exact version, and `mise.lock` pins each download by SHA-256. `mise install` fetches the prebuilt binaries in about 3 s. CI installs the same set with `jdx/mise-action` | One place names every tool version, for this machine and for CI. Omarchy ships mise, so there is nothing to install first | `cargo install` (compiles each tool for minutes), a second version list inside the workflow (`taiki-e/install-action`, per-tool actions), Nix |
| MSRV | `rust-version = "1.100"`, equal to the pin | Fast Forward is an app, not a library, so nobody builds it with an older compiler. The field still lets resolver 3 skip dependencies that need a newer one | `cargo-msrv` and a separate MSRV job |
| Lockfile | `Cargo.lock` committed, `--locked` on every cargo command in the gate | The same dependency versions everywhere; a pull request that changes a dependency shows it in the diff | `--frozen` (needs a vendored or pre-fetched registry) |
| Dependency cooldown | `.cargo/config.toml`: `[registry] global-min-publish-age = "3 days"` (stable since Cargo 1.100) | A hijacked release is usually pulled within days; the resolver never picks a version younger than that. Seen while planning: it held back `pin-project-lite` 0.2.19, then under three days old. Bypass for one named crate after reading its release notes: `CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow cargo update <crate> --precise <version>` | `cargo-vet` and `cargo-crev` (review bookkeeping for a team, not for one person) |
| Formatting | `rustfmt.toml` with stable options only: `edition` and `style_edition = "2024"`, `newline_style = "Unix"`, `use_field_init_shorthand`, `use_try_shorthand`; width stays at the default 100. Gate: `cargo fmt --all --check` | One layout, no arguments about it | The nightly-only options (`imports_granularity`, `group_imports`, `wrap_comments`, `format_code_in_doc_comments`): they need a second toolchain |
| Compiler lints | `[workspace.lints.rust]`, inherited by every crate with `[lints] workspace = true`: `missing_docs`, `missing_debug_implementations`, `unreachable_pub`, `unused_qualifications`, `unused_lifetimes`, `single_use_lifetimes`, `redundant_lifetimes`, `redundant_imports`, `trivial_casts`, `trivial_numeric_casts`, `let_underscore_drop`, `non_ascii_idents`, `ambiguous_negative_literals`, `unit_bindings`, and the `rust_2018_idioms` group | Each one catches a real slip (a public item nobody documented, a dropped lock guard, a needless cast) and almost never needs to be silenced | `unused_results` (fires on every `Vec::push`-like call that returns a value), `unused_crate_dependencies` (wrong for test targets; cargo-shear does the job), `unnameable_types` |
| Clippy groups | `all`, `pedantic` and `nursery` at warn, with these allowed: `redundant_pub_crate` (contradicts rustc's `unreachable_pub`), `suboptimal_flops` (asks for `mul_add`, which is slower without the FMA CPU feature and changes results), `option_if_let_else`, `significant_drop_tightening` (false positives), `missing_const_for_fn`, `must_use_candidate`, `similar_names` and `many_single_char_names` (DSP maths is `x`, `y`, `a1`, `b1`), `cast_precision_loss` (a sample count as a float is everywhere in DSP). `cast_possible_truncation`, `cast_sign_loss` and `cast_possible_wrap` stay on | Pedantic and nursery find real problems at a cost of nine allowed lints | The `cargo` group (`cargo_common_metadata` is for published crates; cargo-deny owns duplicate versions) |
| Clippy restriction lints | 25 picked by hand, in five families. No silent failure: `unwrap_used`, `get_unwrap`, `unwrap_in_result`, `panic`, `panic_in_result_fn`, `todo`, `unimplemented`. No stray output: `dbg_macro`, `print_stdout`, `print_stderr`, `exit`. Explained exceptions: `allow_attributes`, `allow_attributes_without_reason`. Determinism and correctness: `iter_over_hash_type`, `string_slice`, `lossy_float_literal`, `float_cmp_const`, `map_err_ignore`, `error_impl_error`, `filetype_is_file`, `mem_forget`, `clone_on_ref_ptr`. Shape: `mod_module_files`, `undocumented_unsafe_blocks`, `multiple_unsafe_ops_per_block`. Modules that match on `Command` also turn on `wildcard_enum_match_arm`, so a new command cannot fall into a `_` arm | These match the product's rules: output goes through one module, errors carry a message and a hint, the same project prints the same text | The whole `restriction` group (Clippy itself warns against it; its lints contradict each other). `expect_used` (`expect("why this holds")` is the one stated way to assert an invariant), `indexing_slicing`, `arithmetic_side_effects`, `float_arithmetic` and `as_conversions` (they would flag every line of DSP), `missing_docs_in_private_items`, `tests_outside_test_module` (fires on `tests/*.rs`), `std_instead_of_core`, `implicit_return`, `shadow_*`, `absolute_paths`, `default_numeric_fallback`, `missing_assert_message`, `wildcard_enum_match_arm` everywhere (key codes and other foreign enums need `_`) |
| Suppressing a lint | Only `#[expect(lint, reason = "…")]` on the smallest item. `#[allow]` is itself a lint error, and an `expect` that no longer fires is one too. `clippy.toml` lets `#[test]` functions unwrap, panic and print | Every exception is explained and removes itself when it stops being needed | — |
| Unsafe code | `unsafe_code = "deny"` in the workspace lints, plus `#![forbid(unsafe_code)]` as a line of every `src/lib.rs` and `src/main.rs`; the gate's `unsafe` step fails when a crate root lacks it | The audio thread needs no unsafe of ours: cpal and rtrb expose safe APIs, and real-time priority comes through cpal's own feature. The one exception in v1 is the counting allocator in `crates/ff-engine/tests/realtime.rs`, which proves the audio callback allocates nothing; it is a test target, not a crate root, and carries `#[expect(unsafe_code, reason = "…")]` | `cargo-geiger` (counts unsafe in dependencies, which we cannot act on), Miri (nothing unsafe to check) |
| Warnings as errors | Lints are `warn` in the manifest, so half-written code still compiles while editing. The gate turns every warning into an error: `CARGO_BUILD_WARNINGS=deny` (stable since Cargo 1.97, workspace crates only), `cargo clippy … -- -D warnings`, `RUSTDOCFLAGS="-D warnings"` | Strict where it counts, without `#![deny(warnings)]` breaking local work | `RUSTFLAGS="-D warnings"` (applies to dependencies too and throws away the build cache) |
| Manifest lints | `[workspace.lints.cargo]` (stable since Cargo 1.100) at deny: `unused_dependencies`, `unused_workspace_dependencies`, `unused_workspace_package_fields`, `missing_lints_inheritance` | Built into Cargo, no tool to install; the last one fails a new crate that forgets `[lints] workspace = true` | — |
| Unused dependencies | `cargo-shear` 1.14.1: `cargo shear --locked --deny-warnings` | Cargo's own lint skips dev-dependencies; shear parses the source properly and also finds misplaced dependencies and source files no module links | `cargo-udeps` (needs nightly and a full build), `cargo-machete` (a text search its own README calls imprecise) |
| Licences, advisories, duplicates, sources | `cargo-deny` 0.22.3 with `deny.toml`: an allow-list of permissive licences (anything else, copyleft included, fails), `yanked = "deny"`, `unsound = "all"`, `unmaintained = "workspace"`, `multiple-versions = "deny"`, `wildcards = "deny"`, shared versions only in `[workspace.dependencies]`, crates.io as the only source, graph limited to `x86_64-unknown-linux-gnu` | Keeps the licence choice open by proof, not by promise. A duplicate that upstream forces gets a `skip` entry with a reason; measured while planning: none through e01s07, 4 when cpal and midir arrive, 12 with eframe | `cargo-audit` (cargo-deny reads the same advisory database), `unmaintained = "all"` (flags crates deep in the tree that we cannot replace) |
| Tests | `cargo-nextest` 0.9.152 for the whole suite: `cargo nextest run --workspace --all-features --locked`, with `.config/nextest.toml` (`retries = 0`, `fail-fast = false`, a 30 s slow mark and a kill at 60 s). `cargo test --doc` joins the step in e01s02, with the first library crate | Each test runs in its own process, a hung socket test is killed instead of hanging CI, a run that finds no tests fails, and no retry hides a flaky test | Coverage (`cargo-llvm-cov`: a number to chase, not a check), `cargo-mutants`, `cargo-hack` (one feature; the headless build gets one explicit step in e01s10) |
| CLI output | `insta-cmd` 0.7.0 on `insta` 1.49.0: a test runs the real `ff` binary and compares exit code, stdout and stderr with a committed `.snap` file. `INSTA_UPDATE=no` in the gate, so a changed output fails instead of rewriting the file | The CLI's text and JSON are the product's API for agents. A changed word shows up in the pull request's diff and is accepted on purpose | `trycmd` and `snapbox` (a second snapshot system), `assert_cmd` (string matching by hand) |
| Deterministic output | `iter_over_hash_type` (print from a `BTreeMap` or a sorted list), `std::time::SystemTime::now` banned through `clippy.toml`, snapshots hold text and rounded numbers and never audio bytes or hashes, temporary paths are filtered out of snapshots, and no test needs a display, a sound card, a MIDI device or the network (device tests are `#[ignore]`) | The same input prints the same bytes on this machine and in CI | — |
| Documentation | `cargo doc --workspace --no-deps --document-private-items --locked` with warnings as errors, `missing_docs`, and the `rustdoc::all` group | A broken link in a doc comment fails the gate; every public item says what it is | — |
| Spelling | `typos` 1.53.0 over code, docs and specs, with `typos.toml` | Catches misspelt identifiers before they become API. Few false alarms; a real word goes in the config with a comment | `codespell`, `cspell` (dictionary upkeep) |
| Reproducible builds | Reproducible inputs: pinned compiler, committed lockfile, `--locked`, the cooldown. Bit-identical binaries are not a v1 goal | Cargo's `trim-paths` is still unstable and v1 releases no binary | `--remap-path-prefix` through `RUSTFLAGS`, `SOURCE_DATE_EPOCH`, vendoring |
| Public API check | None | — | `cargo-semver-checks` 0.52.0: it compares a library with its published release, and no crate here is published (`publish = false`). The contract that matters is the CLI, and the snapshots of `ff --help` and `ff commands --json` guard it |
| Dependency updates | By hand: `cargo update` in its own pull request. The weekly CI run reports new advisories | Nothing changes unless someone meant it | Dependabot and Renovate (a stream of pull requests for one person to triage) |
| Local hooks | None; `AGENTS.md` says to run `bash tools/check.sh` before every push | CI is the enforcement | `pre-commit`, `lefthook`, `taplo`, `actionlint`, `zizmor`, `sccache` (each is one more tool to install and keep current) |

### CI

`.github/workflows/ci.yml` runs on every pull request, on pushes to `main`, and every Monday. Linux only, on the
pinned runner `ubuntu-26.04`.

| Job | Runs | Notes |
| --- | --- | --- |
| `lint` | `bash tools/check.sh fmt typos unsafe deny shear` | Compiles nothing, so a formatting or licence problem fails fast |
| `test` | `bash tools/check.sh clippy test doc` | One build serves all three steps. `Swatinem/rust-cache` restores the dependency build and saves it only from `main`, so pull requests cannot poison or bloat the cache |
| `ci` | Succeeds only when `lint` and `test` did | The one required status check, so jobs can be added or renamed without touching branch protection |

- Actions are pinned by commit: `actions/checkout` v7.0.1, `Swatinem/rust-cache` v2.9.3 and `jdx/mise-action`
  v5.5.0 with mise 2026.12.2. The mise action reads `mise.toml` and `mise.lock`, checks each download against its
  checksum and caches the installed tools. The compiler comes from `rustup toolchain install`.
- `permissions: contents: read`, `persist-credentials: false`, no secrets, a timeout on every job, and
  `concurrency` cancels the older run when a pull request gets a new push. `CARGO_INCREMENTAL=0`.
- A story that needs a system package adds it to the `test` job: e01s08 adds `libpipewire-0.3-dev`,
  `libclang-dev` and `libasound2-dev` (cpal links ALSA on Linux whichever host it uses, and midir in e01s09 needs
  the same), and e01s13 adds `desktop-file-utils` for its launcher test.
- Stories extend the gate and the dependency rules as the tree grows, each change with its reason in the spec:
  e01s02 adds doctests to the `test` step; e01s08 adds the first `skip` entries to `deny.toml` for duplicate
  versions under cpal; e01s10 adds a `headless` step for the build without the window, more `skip` entries for
  the egui and wgpu tree, and one licence exception for the fonts embedded by `epaint_default_fonts`.
- Outside the stories: the conductor creates the public repository `ricardofelixb/fast-forward`, pushes a bootstrap
  commit that holds only this capsule, and after e01s01 merges makes the `ci` check required on `main`.

## 7. Deferred after v1

Audio recording and audio tracks · plugin hosting (CLAP, VST3, LV2) · sample-based instruments and drum kits ·
mixer features beyond volume and mute (pan, sends, buses, a master chain, meters) · automation and tempo changes
over time · time signatures other than 4/4 · clips and an arrangement view (a track holds one list of notes) ·
quantize, count-in, sustain pedal and other MIDI controllers · MIDI file import and export · auditioning a note
on click in the piano roll · MCP server · in-app chat and API keys · undo history across separate headless
`ff -p` runs · MIDI hot-plug without `ff midi rescan` · an output device picker (the app follows the PipeWire
default) · chorus and more blocks · a graphical patch editor (v1 has a keyboard patch panel) · macOS and Windows ·
following Omarchy's language setting (the user confirmed English only for v1) · following Hyprland's window rounding (corners
are always sharp) · a PKGBUILD and an omarchy-pkgs package (v1 installs its launcher entry with
`ff launcher install`) · opening `.ffp` files from a file manager · a licence (the public repository carries none, so all rights
stay reserved until the user picks one) · released binaries and bit-identical builds.
