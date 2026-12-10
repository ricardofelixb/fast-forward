# e17s12: BROWSER, 4-D navigation, QUANTIZE and PLUG-IN in the window

## Requirements
MODIFIED: **Before:** after e17s08, the 4-D pushes only move between tracks and PLUG-IN on a built-in patch only shows a message; BROWSER and QUANTIZE do nothing. The window opens the instrument picker from `open_patch_picker` (crates/ff-ui/src/app.rs:1181) and keeps piano-roll selection in `selected: BTreeSet<String>` (crates/ff-ui/src/piano_roll.rs:75); it has no quantize action. **After:** when the window is open, the keyboard drives it like the computer keyboard does.

- ff-engine: `pub enum UiRequest { Browser { track }, PatchPanel { track }, Key(UiKey), Quantize { track } }` with `UiKey { Up, Down, Left, Right, Enter }`. `Controller::link(&self) -> UiLink`; the window calls `UiLink::attach(wake: Box<dyn Fn() + Send + Sync>) -> Receiver<UiRequest>` once, and the controller then sends requests and calls `wake` instead of acting headless. When the window closes the receiver drops and the controller falls back to the headless behaviour of e17s08.
- ff-ui: `App::with_controller(receiver)` and `UiOptions` carrying an optional `UiLink`, set by crates/ff-cli/src/route.rs `start_window` (189–203); `UiOptions` stops being `Copy` if needed. The app drains the receiver each frame, the way `follow_desktop` drains its channel (app.rs:236–240), and handles:
  - `Browser`: the same path as the picker shortcut, `open_patch_picker` for the armed track.
  - `PatchPanel`: opens the patch panel for the track (PLUG-IN on a built-in patch).
  - `Key`: injected in `raw_input_hook` (app.rs:1927) as the matching key press (`ArrowUp`, `ArrowDown`, `ArrowLeft`, `ArrowRight`, `Enter`), so the 4-D pushes and press act in whatever has focus: the picker's category and list (crates/ff-ui/src/keys.rs:122–165), the piano roll or the track list.
  - `Quantize`: `NoteQuantize { note: <selected piano-roll note IDs>, grid: <one division of the roll's current grid>, amount: 100.0 }` through the session (crates/ff-ui/src/piano_roll/view.rs:101–104 for the grid), one undo step. With no notes selected the status line says `Select notes to quantize`.
- Bindings: BROWSER sends `Browser`; QUANTIZE sends `Quantize`; 4-D Up, Down, Left, Right and Press send `Key`; PLUG-IN on a built-in patch sends `PatchPanel`. Encoder turns keep selecting tracks (e17s08). Without a window, BROWSER and QUANTIZE show `Open the window` on the screen.
- The window gains no new controls or look, so no shot scene changes.

Reason for Depth: injecting key presses reuses every existing keyboard binding of the window instead of a second navigation model.

Impact: `crates/ff-engine/src/controller.rs` (link), `controller/bindings.rs`; `crates/ff-ui/src/app.rs` (options, drain, `raw_input_hook`, quantize), `crates/ff-ui/src/piano_roll.rs` (selected IDs and grid accessor); `crates/ff-cli/src/route.rs` window path. Dependents: every `UiOptions { parse_line }` construction in ff-ui tests and ff-cli; `raw_input_hook`'s paste filtering must keep working. Test gap: no test sends input to the window from another thread; quantize from the window is new.

Accepted limits: 4-D navigation acts on the focused view only, so it does nothing while the window has no keyboard focus target. Quantize uses the piano roll's current grid at full strength; there is no quantize setting on the keyboard.

## 17. Acceptance
- New `crates/ff-ui/tests/controller.rs` with `egui_kittest` and the roll fixtures (crates/ff-ui/tests/fixtures/roll.rs): a `Browser` request opens the instrument picker for the armed track and `Key(Down)` then `Key(Enter)` picks the next entry as the arrow keys would; `PatchPanel` opens the patch panel; `Quantize` with two selected off-grid notes moves them onto the grid in one undo step and leaves unselected notes alone; `Quantize` with no selection shows the status message.
- New `crates/ff-engine/tests/controller_window.rs`: with a link attached, BROWSER, QUANTIZE, the 4-D pushes and PLUG-IN on a built-in patch send the expected `UiRequest`s and call the waker; after the receiver drops, Up and Down select tracks again and BROWSER shows `Open the window`.
- `crates/ff-ui/tests/patch_picker.rs` and `crates/ff-ui/tests/piano_roll_keyboard.rs` pass.
