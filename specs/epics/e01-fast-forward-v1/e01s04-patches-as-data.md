# e01s04 — Instruments are data: patches from voice blocks

## 1. Story

As an agent asked for "a warm pad", I build a patch by adding blocks, cabling them and setting values with
commands, assign it to a track and render it, so that a sound is something I describe with data and never with
code. "Darker" is one `ff block set`.

## 2. Type, risk, context

- Type: feature. Risk: P0. BCPs: 8.
- Depends on: e01s03.
- Shared reference: `specs/epics/e01-fast-forward-v1/architecture.md` §2 and §4.

Accepted limits: voice blocks only (`osc`, `noise`, `filter`, `env`, `lfo`, `amp`); effects and the factory kit
come in e01s05; one factory patch, `init`; no feedback cables; at most 32 blocks per patch and 16 voices per
track; an `lfo` runs per voice and restarts on each note; changing a patch is heard offline only until e01s08.

## 3. Context

After e01s03 every track plays the fixed voice wired in code in `crates/ff-dsp` (saw `Osc` into `Env`). This story
replaces that wiring with a compiled patch graph and adds the patch model and commands.

Files touched: new `crates/ff-core/src/{blocks.rs, patch.rs}`, `crates/ff-core/src/{command.rs, registry.rs,
model.rs, file.rs}`, new `crates/ff-dsp/src/blocks/{noise.rs, filter.rs, lfo.rs, amp.rs}`,
`crates/ff-dsp/src/{graph.rs, voice.rs, mixer.rs}`, new `patches/init.json`, `crates/ff-cli/src/output.rs`.

No new external packages.

## 5. Requirements

#### ADDED: Block catalog (`ff-core/src/blocks.rs`)

The catalog is static data: for each kind its scope, audio inputs, outputs and parameters (name, type, range,
default, unit, whether a cable may modulate it and in which unit).

| Kind | Audio in | Out | Parameters (default; range) | Modulation ports |
| --- | --- | --- | --- | --- |
| `osc` | — | `out` | `wave` saw (sine, saw, square, triangle); `octave` 0 (−3–3); `semi` 0 (−12–12); `detune` 0 ct (−100–100); `level` 1 (0–1) | `pitch` in semitones, `level` |
| `noise` | — | `out` | `level` 1 (0–1) | `level` |
| `filter` | `in` | `out` | `mode` lowpass (lowpass, highpass, bandpass); `cutoff` 2000 Hz (20–20000); `resonance` 0.1 (0–1); `keytrack` 0 (0–1) | `cutoff` in semitones, `resonance` |
| `env` | — | `out` (0–1) | `attack` 0.005 s (0.001–10); `decay` 0.1 s (0.001–10); `sustain` 0.7 (0–1); `release` 0.15 s (0.001–20); `velocity` 1 (0–1) | — |
| `lfo` | — | `out` (−1–1) | `shape` sine (sine, triangle, square, saw); `rate` 5 Hz (0.01–40) | `rate` |
| `amp` | `in`, `cv` | `out` | `gain` 1 (0–2) | `gain` |

Built-in endpoints: source `note.vel`, sink `out.in`.

#### ADDED: Patch model and commands (`ff-core`)

- `Patch { name, blocks: [Block { id, kind, params }], cables: [Cable { from, to, amount }] }`; a project holds
  `patches`, each behind `Arc`; `Track` gains `patch` (a patch name, default `init`).
- Patch names: lowercase letters, digits and `-`, 1–32 characters, unique. Block ids: the same alphabet, unique in
  the patch; without `--id` the id is the kind plus the lowest free number (`osc2`).
- Edit commands, each one undo step: `patch new <name> [--from <patch>]` (without `--from` the patch is empty),
  `patch remove <name>`, `patch rename <name> <new>`, `block add <patch> <kind> [--id ID]`,
  `block remove <patch> <block>` (also removes its cables), `block set <patch> <block>.<param> <value>`,
  `cable add <patch> <from> <to> [--amount A]`, `cable remove <patch> <from> <to>`, `track patch <t> <patch>`,
  and `track add [name] --patch <patch>`.
- Validation, with messages that list the valid choices: unknown kind, block, parameter or port; value outside
  its range or not one of the listed words; `from` is not an output; `to` is not an input or modulation port;
  `--amount` on an audio input; a duplicate cable; a cable that closes a loop; more than 32 blocks; removing a
  patch that a track uses (the message names the tracks).
- Factory patches are read-only: editing `init` fails with
  `init is a factory patch. Copy it first: ff patch new mypad --from init`.
- `init` lives in `patches/init.json`, embedded with `include_str!`: `osc1` (saw) → `filter1` (cutoff 20000) →
  `amp1`, `env1.out` → `amp1.cv`, `amp1.out` → `out.in`, with the envelope values of e01s02.
- The project file stores project patches only; a track may name a factory patch. Loading a file whose track
  names a missing patch fails with a clear message.

#### ADDED: Patch engine (`ff-dsp`)

- One DSP struct per catalog kind. A test fails when a catalog kind has no DSP struct or a parameter the struct
  does not handle.
- `compile(&Patch) -> CompiledPatch`: blocks in dependency order, cables resolved to buffer indices, all memory
  for 16 voices allocated here. `Mixer::process` still does not allocate.
- Audio is computed per sample; modulation is updated at least every 64 samples. `filter` is a state-variable
  filter that stays stable over the whole cutoff and resonance range, including under modulation.
- `keytrack` 1 moves the cutoff one octave per octave of note pitch, measured from C4.
- A voice is freed when the note is off and every `env` in the patch has finished; a patch without an `env` fades
  the voice out over 5 ms at note off.
- A patch where nothing reaches `out.in` renders silence.
- `noise` uses a generator seeded from the note id, so renders stay bit-identical.
- Reason for depth: `CompiledPatch` separates the editable description from the allocation-free form the audio
  thread runs, which e01s08 swaps in live.

#### ADDED: Queries (`ff-cli`)

- `ff blocks [--json]`: the catalog. JSON: `{"blocks":[{"kind","scope","inputs","outputs","params":[{"name",
  "type","default","min","max","unit","values","modulation":{"unit"}}]}],"endpoints":{…}}`.
- `ff patch list [--json]`: project and factory patches, with the tracks that use each.
- `ff patch show <patch> [--json]`: blocks with every parameter value and unit, then cables as `from → to`
  (with `× amount` for modulation). Text adds a warning line when nothing reaches `out.in`.
- `ff state --json` now includes `patches`.

## 17. Acceptance

- `bash tools/check.sh` passes and the pull request's `ci` check is green.
- `ff blocks --json` lists the six kinds; every parameter has a default inside its range.
- The warm pad command sequence in architecture.md §2 (up to `ff track patch t1 pad`) runs without error on a
  new project with one track, and `ff patch show pad` lists two oscillators.
- Rendering a held C3 with `filter1.cutoff` at 500 has a lower spectral centroid than the same render at 5000.
- A cable `env2.out → filter1.cutoff --amount 48` makes the first 50 ms of a note brighter than its sustain.
- A cable `lfo1.out → osc1.pitch --amount 0.5` produces measurable pitch variation; without it the pitch is steady.
- `ff -p song.ffp block set init osc1.wave sine` exits 1 with the factory patch message.
- `ff -p song.ffp cable add pad filter1.out filter1.in` exits 1 and names the loop.
- `ff -p song.ffp block set pad filter1.cutoff 99999` exits 1 with `cutoff must be between 20 and 20000 Hz`.
- Every patch and block command undoes and redoes to equal projects.
- A six-note chord on `init` peaks below 1.0, and two renders of a patch that contains `noise` are bit-identical.
- The e01s02 and e01s03 end-to-end tests still pass.

### Verification Script

```bash
set -euo pipefail
bash tools/check.sh
cargo build -p ff-cli --locked
ff=target/debug/ff
tmp=$(mktemp -d)
p="$tmp/song.ffp"
"$ff" blocks --json | jq -e '[.blocks[].kind] | index("filter") != null'
"$ff" project new "$p"
"$ff" -p "$p" track add keys
"$ff" -p "$p" patch new pad --from init
"$ff" -p "$p" block add pad osc --id osc2
"$ff" -p "$p" block set pad osc2.detune 9
"$ff" -p "$p" cable add pad osc2.out filter1.in
"$ff" -p "$p" block set pad filter1.cutoff 900
"$ff" -p "$p" block set pad env1.attack 0.6
"$ff" -p "$p" track patch t1 pad
"$ff" -p "$p" note add t1 C3 0 4
"$ff" -p "$p" patch show pad
"$ff" -p "$p" patch show pad --json | jq -e '.blocks | length == 5'
"$ff" -p "$p" render "$tmp/pad.wav"
! "$ff" -p "$p" block set init osc1.wave sine
! "$ff" -p "$p" cable add pad filter1.out filter1.in
rm -rf "$tmp"
```
