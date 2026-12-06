# e10s09: Provenance, guide and the installed-binary check

## 1. Story

Prove the installed library works in a directory with no assets, and explain how the sounds were made.

3 BCPs. Risk P2. Depends on: e10s08. One PR; no new packages.

Accepted limits: No packaging service, download, or license decision. Installed smoke checks the agreed subset without requiring e09 assets.

## 3. Context and dependents

README currently describes only six flat rows; ff-cli/tests/patches.rs exercises a build product, not an installed copy. Dependents: packaging and command examples, all embedded patch assets. Add tools/installed-library.sh and an ff-core provenance membership test. Share the checked test manifest of expected names and real categories with this smoke test; do not compile the test oracle into the product.

## 5. Requirements

#### ADDED: Provenance, guide and the installed-binary check

**Before:** Build-tree tests can pass even if installed ff needs checkout-relative files. There is no consolidated library provenance guide.

**After:** Prove the installed library works in a directory with no assets, and explain how the sounds were made.
Consolidate the batch design notes in patches/PROVENANCE.md: name, origin, musical intent and synthesis method for each new patch; identify the retained six separately using repository evidence rather than inventing authors. Record author or contributing commit for each batch, no reference audio or external sources, and link the official Live browser chapter as interaction-only research. No license or license claim. README: B search/focus, CLI examples including factory:<name>, collision resolution, undo, preview vs assign and drum defaults.

## 17. Acceptance

Install with cargo install --locked --path crates/ff-cli --root into a temporary absolute prefix; cd to a separate empty temp working directory, isolate HOME/config, invoke only the absolute installed ff. Create a saved note project, list JSON, verify each of the expected 66 IDs once and its actual category (ignore unrelated entries). Assign every ID, add a fixed test note for its role and render, check nonempty finite audible PCM, fail on any command or mismatch. No server/device required; remove temp files on exit. Test provenance covers every named member, review names and credits manually, leave license and README license statement untouched.

### Verification Script

```bash
set -euo pipefail
bash tools/installed-library.sh && test -s patches/PROVENANCE.md && grep -q 'This repository has no licence yet.' README.md && cargo nextest run -p ff-core --locked -E 'test(provenance)'
```
