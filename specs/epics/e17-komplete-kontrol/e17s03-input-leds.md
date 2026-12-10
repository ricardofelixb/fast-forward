# e17s03: Decode controls and encode LED and mode reports

## Requirements
ADDED: **After:** `ff-kontrol` turns raw input reports into control events and builds every output report except the screen, for each model, from the layouts in `crates/ff-kontrol/PROTOCOL.md`. It has no I/O and no clock.

- `crates/ff-kontrol/src/input.rs`:
  - `pub enum Button { Shift, Scale, Arp, Undo, Quantize, Ideas, Loop, Metro, Tempo, Play, Rec, Stop, PresetUp, PresetDown, PageLeft, PageRight, Browser, Plugin, Track, OctaveDown, OctaveUp, Up, Left, Right, Down, Press }`. `Up`…`Down` are the 4-D pushes and `Press` the 4-D press. Bit positions come from PROTOCOL.md, not from this list's order.
  - `pub struct Controls { buttons: u64, knobs: [u16; 8], touched: u8, encoder: u8 }` and `pub fn parse(model: Model, report: &[u8]) -> Result<Controls, ReportError>`; a wrong report ID or length is an error the caller skips.
  - `pub fn encode(model: Model, controls: &Controls) -> Vec<u8>`, the inverse of `parse`, so engine tests can synthesize any state.
  - `pub enum Event { Pressed(Button), Released(Button), Turned { knob: u8, steps: i32 }, Touched { knob: u8, on: bool }, Encoder { steps: i32 } }` and `pub struct Decoder` with `Decoder::new(model)` and `feed(&mut self, report: &[u8], out: &mut Vec<Event>)`. The first report after `new` only sets the baseline and yields no events, so connecting never moves a value. Knob deltas are taken modulo the position range (about 1000) into the half-open range around zero, so a wrap reads as a small step; whole detents become `steps` and the remainder is kept per knob, so a fast accelerated turn yields its full step count. Encoder steps use the model's position field (M32: low nibble of byte 24; A-series: byte 28). Both wrap modulo 16 and use the clockwise direction documented in PROTOCOL.md.
- `crates/ff-kontrol/src/leds.rs`: `pub enum Level { Off, Dim, Bright }`, `pub struct Leds` keyed by `Button`, `pub fn report(model: Model, leds: &Leds) -> Vec<u8>` (report 0x80 plus one byte per LED index, with the off, dim and bright values from PROTOCOL.md), and `Button::has_led()`. Buttons without an LED are ignored.
- `crates/ff-kontrol/src/mode.rs`: `pub fn host_mode() -> [u8; 3]` and `pub fn midi_mode() -> [u8; 3]`, the reports documented in PROTOCOL.md (`a0 03 04` and `a0 07 00`).
- A-series layouts come from PROTOCOL.md's A-series section and stay `Model::verified() == false`.

Reason for Depth: `Decoder` holds the previous `Controls` and the per-knob remainders, the only state needed to turn absolute positions into relative events; keeping it here lets every engine test drive the controller with plain `Controls` values.

Impact: new `crates/ff-kontrol/src/{input,leds,mode}.rs` and their re-exports in `lib.rs`. Dependents: e17s05 and every later controller story. Test gap: e17s01 did not record captures; the reference layouts need automated coverage before the hardware check.

Accepted limits: Both models are tested on synthetic reports built from PROTOCOL.md. Real M32 report capture and replay, LED checks and all A-series hardware acceptance are deferred to e17s14. The octave buttons are decoded but firmware-local, so later stories bind nothing to them. Pedal bits are not decoded.

## 17. Acceptance
- New `crates/ff-kontrol/tests/input.rs` uses synthetic M32 and A49 reports from the PROTOCOL.md layouts. Each button yields exactly `Pressed(button)` then `Released(button)`; three detents right total `+3` steps and three left `-3`; a fast turn yields all detents; wrap gives small signed steps; all eight touches give `Touched`; the 4-D dial gives signed steps both ways; idle and the first valid report give no events; synthetic control states round-trip through `parse` and `encode`.
- New `crates/ff-kontrol/tests/leds.rs` checks every LED index and level against the documented report bytes and verifies `host_mode` and `midi_mode`.
- `crates/ff-kontrol/tests/fixtures.rs` remains unchanged and ignored until e17s14 records the M32 captures.
