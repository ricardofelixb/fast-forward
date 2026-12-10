# e17s04: Draw and encode the 128×32 screen

## Requirements
ADDED: **After:** `ff-kontrol` draws the three screen views the controller needs into a 1-bit frame and encodes the frame into the screen reports PROTOCOL.md documents. Like NI's software, the knob page shows each knob's name and value.

- `crates/ff-kontrol/src/screen.rs`: `pub struct Frame` (128×32 bits, all off) with `set(x, y, on)`, `get`, `fill(x, y, w, h, on)`, `text(x, y, &str, scale: u8)` and `pub fn to_ascii(&self) -> String` (32 lines of 128 `#` or `.`), used by tests.
- `crates/ff-kontrol/src/font.rs`: an original 3×5 pixel font with a 4-pixel advance for ASCII 32–126, drawn for this crate. Other characters render as `?`. `scale` 2 doubles every pixel for the detail view.
- Views, all pure functions returning a `Frame`:
  - `pub struct KnobLabel { pub name: String, pub value: String, pub fraction: Option<f32> }`.
  - `page(title: &str, page: usize, pages: usize, knobs: &[Option<KnobLabel>; 8]) -> Frame`: line 0 holds the title on the left and `page/pages` on the right; below a one-pixel rule, two rows of four 32-pixel columns (knobs 1–4, then 5–8), each with the name, the value and, when `fraction` is set, a one-pixel bar under the value. Text is cut to the column width (8 characters at scale 1). Empty slots stay blank.
  - `detail(name: &str, value: &str, fraction: Option<f32>) -> Frame`: the name at scale 1 and the value at scale 2, with a full-width bar.
  - `message(lines: &[&str]) -> Frame`: up to five lines at scale 1, centred vertically.
- `pub fn reports(model: Model, frame: &Frame) -> Vec<Vec<u8>>`: the header, the byte layout (expected: one byte per column of eight pixels, bit 0 at the top), inversion, and the split into writes (expected: two 256-byte halves at page offsets 0 and 2) exactly as PROTOCOL.md records for each model.
- Golden frames are plain text files in `crates/ff-kontrol/tests/fixtures/screen/*.txt` in the `to_ascii` format; a failing comparison prints the actual frame so a reviewer can update the file deliberately.

Reason for Depth: `Frame` separates layout from the device encoding, so layouts are reviewed as text and report bytes are checked independently of rendering.

Impact: new `crates/ff-kontrol/src/{screen,font}.rs`. Dependents: e17s05 and every story that changes what the screen shows. Automated tests check the documented report bytes but cannot establish what a keyboard displays.

Accepted limits: One small font; no proportional text, no scrolling of long names (they are cut). Non-ASCII track and parameter names show `?` for each unsupported character. Visual verification on the M32 and A-series is deferred to the hands-on session in e17s14.

## 17. Acceptance
- New `crates/ff-kontrol/tests/screen.rs` comparing `to_ascii` with golden files for: a full page of eight knobs with bars, a page with empty slots and a long title, a detail view, a three-line message, and a name longer than its column.
- Every glyph for ASCII 32–126 fits 3×5 and no two printable glyphs are identical except where the font defines them so on purpose (space only).
- `reports(Model::M32, frame)` for the probe's test frame equals `crates/ff-kontrol/tests/fixtures/screen/m32-probe.hex`. The fixture comes from the probe's inverted, bit-0-at-top writes to a temporary file and is not a hardware capture. Synthetic expectations check the same frame for each A-series model against PROTOCOL.md.
