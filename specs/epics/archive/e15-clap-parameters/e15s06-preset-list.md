# e15s06: Index and list a plugin's presets

## Requirements
ADDED: **After:** `ff-clap` indexes a plugin's presets through `clap.preset-discovery-factory` and the CLI lists them.

- Enable the clack-extensions `preset-discovery` feature. clack's `PresetDiscoveryFactory` tries the final ID `clap.preset-discovery-factory/2` before the compat draft ID; do not add draft handling of our own.
- New module `crates/ff-clap/src/presets.rs`: a process-wide index keyed by plugin ID, built on one dedicated thread named `ff-clap-presets`. Never index on the audio thread, and not on the owner thread, which services editor timers. `Entry` is not `Send`, so the thread loads its own entry with the existing `Entry::load_trusted`, using the bundle path that the cached `Catalog` found. No new unsafe call site is added. For each provider in `provider_descriptors()` it calls `Provider::instantiate` with an `IndexerImpl` that records declared file types, locations and soundpacks.
- Crawl each FILE location: a file is used as is, a folder is walked recursively in sorted path order, files are kept when their extension matches a declared file type (all files when none is declared), and each folder is visited once by canonical path, which stops symlink loops. Call `get_metadata` once per file; PLUGIN locations get one call with no path. Keep presets that name this plugin ID, or that name no plugin.
- Each preset: `name`, `ref`, `category`, `collection`, `location`, `features`, `factory` and `user` flags. `ref` is the file path, or `path#load_key` / `plugin#load_key` for container presets, and is unique within a plugin. `category` is the file's parent folder relative to the declared location (for example `1 BASS`), or else the first feature. `collection` is the soundpack name, or else the declared location's name. Metadata errors are counted, not fatal.
- `plugin preset list <track> [--find TEXT] [--no-wait]` replies `{"track", "plugin", "supported", "complete", "skipped", "presets": [...]}`, sorted by category then name. `--find` keeps presets whose name, category, collection or features contain every term, ignoring case. Without `--no-wait` it waits for the index. With `--no-wait` it returns `complete: false` and no presets while indexing, so the UI can poll. A plugin without the factory replies `supported: false` and an empty list. A track without a plugin fails with `not_plugin_track`.
- Skill: `@ plugin preset list` in commands.md; sound-and-mix.md explains search terms, `ref`, and that the first listing indexes the plugin's preset files.
- Fixture: implement a preset discovery factory with one provider declaring a file type `ffpreset`, a FILE location `$FF_TEST_CLAP_SYSTEM_ROOT/presets` when that folder exists, and a PLUGIN location with two container presets (`Quiet` and `Loud`, which set Level 0.25 and 1).

Reason for Depth: one index per plugin and process, built off the audio and owner threads, gives the CLI and the picker the same answer without a second crawl; the CLAP spec asks hosts to crawl FILE locations themselves.

[OK] clack-extensions 0.2.0 feature `preset-discovery`: same crate and version already in the workspace; no new crate, so `deny` only needs to rerun.

Impact: `Cargo.toml` workspace feature list and `crates/ff-clap/Cargo.toml`; `crates/ff-clap/src/lib.rs`, `discovery.rs` (`Catalog::entry`); fixture `src/discovery/fixture.rs`; `registry.rs`; the query path that answers `plugin list`; `crates/ff-cli/src/output.rs`; commands snapshot; skill. Test gap: no preset code or tests exist. About 420 authored lines.

Accepted limits: The index is per process, so every `-p` call indexes again; indexing Diva's 1432 presets is repeated on each call. The index is not refreshed when files change during a session. Presets are not filtered by `IS_DEMO` or `IS_FAVORITE` flags, and creators, descriptions and timestamps are not reported.

## 17. Acceptance
- New `crates/ff-clap/tests/presets.rs`: a temporary presets folder with nested `.ffpreset` files, a non-matching file and a symlink loop yields the exact sorted list with categories, collection and refs; the PLUGIN container presets appear; a metadata error is counted in `skipped`; a plugin without the factory reports unsupported; two requests for one plugin index once.
- New `crates/ff-cli/tests/plugin_presets.rs`: `plugin preset list t1 --json` on a fixture track; `--find quiet`; `--no-wait` reports `complete: false` before the index finishes and the full list afterwards; native track error.
- Commands snapshot reviewed; skill tests pass; `bash tools/check.sh unsafe deny shear` passes.
