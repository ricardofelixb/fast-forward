# e11s04: Read one routed mono channel without blocking capture

## 1. Story

Expose an in-process bounded reader for one explicit track following capture-contract.md. Make generation, known dropped frames and xruns observable in input status JSON/text; preserve route-loss state without relying on a final audio callback. A test reader is the first consumer. No pitch code or sample export.

8 BCPs. P0. One PR. Dependencies: e11s02.

Accepted limits: One mono subscription, finite queue; loss is observable, not prevented. No latency compensation or synced clocks.

## 3. Context and dependents

`crates/ff-engine/src/session.rs` owns routing lifetime; input producer from s01 supplies deinterleaved values and peaks. `live.rs`, `transport.rs`, `recorder.rs` own output-side timing; `midi.rs` uses bounded rings and off-callback reclamation. Dependents are e12's note consumer and existing CLI/UI diagnostics, not the project serializer or mixer. Realtime and MIDI tests cover output/notes, not capture overrun, cross-generation reads, clock independence or retirement during loss. [OK] existing rtrb, allocation-counter and CPAL. No new dependency. See capture-contract.md for reason and exact clock/drop semantics.

## 5. Requirements

#### ADDED: Read one routed mono channel without blocking capture

Expose an in-process bounded reader for one explicit track following capture-contract.md. Make generation, known dropped frames and xruns observable in input status JSON/text; preserve route-loss state without relying on a final audio callback. A test reader is the first consumer. No pitch code or sample export.

## 17. Acceptance

1. Use a fake timestamped stereo source, different left/right sequences, integer formats and variable callback lengths including >8192 frames. Assert selected samples, rate, route, indices and generation before/after select, reassign, undo, deletion, project open and rebind. Reject a second reader. No capture on attach when Off.
2. Stall reader until overflow; assert exact dropped input frames including partial writes, a marked next span and independent peak updates. Test full-queue loss with no subsequent callback, rapid same-ID restart and stale producer/reader events. Unknown-length xrun invalidates continuity without inventing a count.
3. Use allocation-counter on warmed producer and consumer loops including full, empty, discontinuity and detach paths; assert zero allocations and frees, inspect callback ownership for blocking or destructor work. Check no regression to output realtime tests. With independently advanced input/output clocks and transport seek/loop, demonstrate next-boundary note timing using a test marker, not a conversion between frame domains.
4. Test diagnostics through CLI, separate known drops and xruns. Document e12 attachment, gap reset and release behavior using the contract. e12 is a downstream consumer, not a prerequisite.

### Verification Script

1. Deliver the contract and verify samples, clocks, overflow and restart with an in-process consumer. → verify: `cargo nextest run --locked -p ff-engine --test input_feed`
2. Prove realtime bounds and expose loss counters through live command output. → verify: `cargo nextest run --locked -p ff-engine --test input_realtime && cargo nextest run --locked -p ff-engine --test realtime && cargo nextest run --locked -p ff-cli --test input_feed`
