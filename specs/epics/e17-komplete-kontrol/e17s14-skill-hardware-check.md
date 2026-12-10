# e17s14: Controller skill reference and the hardware check

## Requirements
ADDED: **After:** the agent skill explains the keyboard support, a device smoke test exists for machines with a keyboard, and the whole epic has been checked by hand on the M32, and on the A61 when it is connected.

- New `crates/ff-cli/skill/references/controllers.md` (within the 200-line reference budget, crates/ff-cli/src/skill/gate.rs:202), registered in `REFERENCES` (crates/ff-cli/src/skill.rs:19–35) and linked from crates/ff-cli/skill/SKILL.md with one line (SKILL.md stays under its 100-line limit). It covers: supported models and which are verified; `controller setup` once per machine and `controller status` with its states; that keys and touch strips arrive as MIDI and need no setup; the button map (transport, edit row, pages, mute and solo, presets, 4-D encoder, TRACK, PLUG-IN, BROWSER, SHIFT combinations, buttons without a function); how knobs map built-in patches and CLAP instruments, one undo step per turn, and the factory copy; presets; what the screen shows; SHIFT+PLUG-IN for MIDI mode; count-in; and the accepted limits from scope.yaml.
- New `crates/ff-engine/tests/controller_device.rs` with `#[ignore = "requires a Komplete Kontrol keyboard"]` tests, following crates/ff-engine/tests/device_smoke.rs: it finds a keyboard with `ff_kontrol::find` on `/sys` and `/dev`, checks access is `Ok`, writes `host_mode()`, every LED bright, a test frame, then `midi_mode()`, LEDs off and a blank frame, and fails with the `controller status` hint when no keyboard or no access is found.
- After the manual check: PROTOCOL.md records the A61 results (or `A61: not yet connected`), and `Model::A61.verified()` becomes true only if every A61 step matched. A difference found on the A61 is recorded in PROTOCOL.md and becomes a follow-up story rather than a change here.

Reason for Depth: the reference is the only place an agent learns that the keyboard needs no commands besides the one-time setup.

Impact: new `crates/ff-cli/skill/references/controllers.md`, `crates/ff-cli/src/skill.rs` `REFERENCES`, `crates/ff-cli/skill/SKILL.md`; new `crates/ff-engine/tests/controller_device.rs`; `crates/ff-kontrol/PROTOCOL.md` and `crates/ff-kontrol/src/models.rs` after the check. Dependents: `fast-forward skill` output and `skill install`. Test gap: no automated test can press the buttons; the manual check covers that.

Accepted limits: CI never runs the device tests. The A-series stays unverified until an A-series keyboard is checked by hand.

## 17. Acceptance
- `cargo nextest run --locked -p ff-cli -E 'test(skill_)'` passes with the new reference linked and registered.
- `cargo nextest run --locked -p ff-engine --test controller_device --run-ignored all` passes on this machine with the M32 connected and the rule installed.
- The automated controller tests of e17s05–e17s12 still pass.

### Final musician check

Run on the M32 after `controller setup`, with `fast-forward` (window) on a song with two note tracks, one with a built-in factory patch and one with a CLAP instrument, then again with `serve` alone. Record the result of each step in PROTOCOL.md under `Manual check` with the date and firmware version.

1. Unplug and replug the keyboard while the window is open: within two seconds the screen shows the selected track's knob page and the keys play.
2. PLAY, PLAY, SHIFT+PLAY, STOP, STOP, LOOP, METRO and TEMPO taps behave as the NI manual mapping in scope.yaml says, and their LEDs follow; `fast-forward play` from a shell lights PLAY.
3. Arm the factory-patch track with the encoder, turn Cutoff: the sound changes smoothly, the screen shows the value, the track now uses `<name>-1`, and one UNDO restores the factory patch. SHIFT+UNDO redoes it.
4. Page through the knobs with M and S; SHIFT+M and SHIFT+S mute and solo with their LEDs.
5. On the CLAP track, turn knobs and check the plugin's own editor (PLUG-IN) follows; PRESET Up and Down step through its presets.
6. BROWSER opens the picker, the 4-D pushes move in it and the press confirms; QUANTIZE quantizes selected notes in the piano roll.
7. SHIFT+REC turns the count-in on; REC counts one bar, then records.
8. SHIFT+PLUG-IN sends knobs as MIDI CC 14–21 (`aseqdump` shows them); press again to return.
9. Quit Fast Forward: the knobs send MIDI again, LEDs are off and the screen is blank.
10. With the A61 connected, repeat steps 1–9 on it and record every difference; if it is not connected, record `A61: not yet connected`.
