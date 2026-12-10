# e17s01: Probe the M32 over HID and record its protocol

## Requirements
ADDED: **After:** the repository holds what every later story needs to drive the keyboard, measured on the real M32 rather than assumed from the references:

- New crate `crates/ff-kontrol` (workspace member through `crates/*`): `Cargo.toml` inheriting workspace fields with no dependencies, `src/lib.rs` with `#![forbid(unsafe_code)]` and a crate doc, and nothing else yet. It exists now because the workspace glob needs a manifest beside the fixtures.
- `crates/ff-kontrol/udev/70-fast-forward-komplete-kontrol.rules`, one comment line and one rule: `SUBSYSTEM=="hidraw", ATTRS{idVendor}=="17cc", ATTRS{idProduct}=="1730|1740|1750|1860", TAG+="uaccess"`. The `70-` prefix sorts it before `73-seat-late.rules`, which applies the tag. e17s02 installs this file; the probe installs it by hand once with one polkit prompt: `pkexec sh -c 'install -m 0644 "$1" /etc/udev/rules.d/ && udevadm control --reload-rules && udevadm trigger --subsystem-match=hidraw' sh crates/ff-kontrol/udev/70-fast-forward-komplete-kontrol.rules`.
- `tools/kontrol-probe.py`, standard library only, run as `python3 -I tools/kontrol-probe.py <command>`:
  - `find` lists `/sys/class/hidraw/*/device/uevent` entries whose `HID_ID` has vendor `17CC` and product 1730, 1740, 1750 or 1860, with node, `HID_NAME` and whether the node opens for reading and writing.
  - `mode host|midi` writes `a0 03 04` (knobs over HID, strips and pedal stay MIDI) or `a0 07 00` (all MIDI).
  - `listen [--seconds N]` prints every input report as hex with a millisecond offset.
  - `record DIR` prompts a person through each control (every button, each knob turned three detents right, three left and once fast, each knob touched, the 4-D encoder turned both ways, pushed four ways and pressed), with a 20-second timeout per prompt, and writes fixture files.
  - `leds` lights each LED index at each candidate level in turn and asks what lit; `screen` writes a test frame (border, a filled top-left 8×8 block and a one-pixel column at x=0) to establish orientation, bit order and inversion.
  - `check DIR` validates fixture files without a device.
- Fixtures in `crates/ff-kontrol/tests/fixtures/m32/`: `idle.hex`, `buttons.hex`, `knobs.hex`, `touch.hex`, `encoder.hex`, `leds.hex`, `screen.hex`. Each file starts with `# model: M32`, `# direction: in|out` and `# report-length: N` lines; each report is one line of space-separated hex bytes, preceded by a `# control: <name> <press|release|right|left|fast|touch|untouch|push-up|...>` comment. OUT fixtures hold only reports a person confirmed on the hardware.
- `crates/ff-kontrol/PROTOCOL.md` answers, marking each fact *measured* or citing the reference it came from: input report ID and length; the bit of every button, the four 4-D pushes, the 4-D press and the eight knob touches; knob position bytes, increment per detent, acceleration and wrap in host mode, and whether knobs still send MIDI CC in host mode (check with `aseqdump -p 'KOMPLETE KONTROL M32'`); where the 4-D turn is reported and which direction counts up; LED report ID and length, the LED index of every lit button, which values look off, dim and bright, and whether the 4-D encoder has LEDs; the screen report header, bytes per write, writes per frame, orientation, bit order, inversion and a write rate that shows no errors; what `a0 07 00` restores, whether a replug resets to MIDI mode, and whether the strips stay MIDI in host mode. An A-series section lists the reference facts (A25 17cc:1730, A49 17cc:1740, A61 17cc:1750; 30-byte input report; 4-D dial at byte 28, one step per change, wrapping; LED report 0x80 plus 21 bytes; screen written as two 256-byte halves at offsets 0 and 2) marked *unverified until the A61 check in e17s14*. A licence section states that no code was copied: Gori/my-kontrol and komplementary-kontrol are GPL-3.0, the giulioz gist has no licence, kontrol-rs is MIT and was used for facts only.
- New `crates/ff-kontrol/tests/fixtures.rs` reads every `.hex` file, checks the header lines, that every report has the declared length and that input reports start with the documented report ID, and that every button named in PROTOCOL.md's table has a press and a release.

The implementer runs `find`, `mode`, `listen` and the write commands; the presses, turns and visual checks need a person at the keyboard, so the implementer asks the conductor for one and records what they report. Stop rule: if no input report arrives in host mode, or LED or screen writes fail or show nothing after trying the variants the references describe, PROTOCOL.md records what was tried and the story ends with that report. No later e17 story starts in that case.

Reason for Depth: the crate is created here only so the fixtures and protocol note live beside the code that will read them; it has no code until e17s02.

Impact: new files only. Dependents: every later e17 story reads the fixtures and PROTOCOL.md. Test gap: nothing in the repository reads HID today; the only device tests are `#[ignore]` audio smoke tests (crates/ff-engine/tests/device_smoke.rs). About 350 authored lines, most of them the probe script and the note.

Accepted limits: The fixtures come from one M32 on firmware as shipped on this machine; the firmware version is recorded if the device reports it. A-series facts stay unverified until e17s14. The probe script is a development tool, not part of the product, and has no tests beyond `check`.

## 17. Acceptance
- `crates/ff-kontrol/PROTOCOL.md` answers every question above for the M32, each fact marked measured or cited, and includes the licence section and the A-series section.
- `cargo nextest run --locked -p ff-kontrol --test fixtures` passes over all seven M32 fixture files; `python3 -I tools/kontrol-probe.py check crates/ff-kontrol/tests/fixtures/m32` exits 0.
- `bash tools/check.sh unsafe shear typos` passes with the new crate.
- The story report says either that the M32 can be driven (buttons read, knobs read in host mode, LEDs and screen written and seen) or which of these failed, in which case the epic stops.
