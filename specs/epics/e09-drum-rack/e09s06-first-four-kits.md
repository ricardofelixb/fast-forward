# e09s06: Four contrasting playable kits

ADDED: ship the shared receive layout and the first four maps from `factory-layout.md`. `rack-studio`: short natural kick and dry noise snare. `rack-boom`: long falling sub and soft top. `rack-chip`: short square/triangle ticks and stepped bright snare. `rack-velvet`: lowpassed brushed snare and soft hat attack. Use only referenced ordinary modular patch definitions; register each once. Copying a factory map must retain qualified pad references and sound identical until edited. Author accents here and reuse them rather than forking graphs for a new family name.

Impact: factory patch embedding/lookup, file validation, query list, audition, existing factory_kit tests and editor/picker consumers. Preserve the six original sounds and any e10 entries; assert expected named sets, not a global count. Previously untested: running installed binary with no repository, every pad referenced only through a factory map and a project patch shadowing a factory hit.

Accepted limits: four of eight kits in this PR; use the common layout, bounds and audio criteria in `factory-layout.md`.

## 17. Acceptance
Test all 32 mappings, no missing assets, distinct measured families and no unused support voices. From a temp directory assign each stable kit identity and render/measure twice; a colliding project name must not change a factory hit. Listen to preview and isolated pads and include the listening notes and provenance with the PR.
