# Komplete Kontrol HID protocol

## M32 probe status

The hardware check is blocked on HID access, not on a failed device write. No
report fixtures have been recorded. Do not start e17s02 until this check runs.

- *Measured:* Linux enumerates the Native Instruments KOMPLETE KONTROL M32 as
  `17cc:1860` with USB revision `0045`. [Gori's M32 notes][m32] identify this
  revision as the device that displays firmware `0.4.5` in its version screen.
  That screen has not been checked on this unit.
- *Measured:* `tools/kontrol-probe.py find` identified the M32's hidraw node,
  but opening it read/write returned `Permission denied`. The polkit request
  to install the udev rule returned `Request dismissed`. `mode host` and
  `listen --seconds 2` also failed to open the node. Neither reached the
  device. LED and screen tests are pending.
- *Measured from the HID descriptor*, not a received packet: input report
  `0x01` is 38 bytes including the ID. Output reports `0x80`, `0xa0` and
  `0xe0` are 22, 3 and 265 bytes including each ID, respectively.

### What to check with access

Use `python3 -I tools/kontrol-probe.py` for the commands below. Start in host
mode and use `listen` while pressing Play and turning knob 1. If both produce
input, run `record crates/ff-kontrol/tests/fixtures/m32` with someone at the
keyboard. Offsets in this note count the report ID as byte 0. For the button
map, record the bit within bytes 1 through 5, with bit 0 at byte 1's low bit.

- [Gori's M32 notes][m32] put knob positions in bytes 6 through 21, two
  little-endian bytes per knob. The notes put touches at bits 25 through 32
  and the 4-D counter in the low nibble of byte 24. Confirm the button,
  push and touch bits, direction, step size, acceleration and wrap on the unit.
- [Gori's M32 notes][m32] describe `a0 03 04` as MIDI for the pedal and
  strips, HID for the knobs, and `a0 07 00` as MIDI for all three. Listen
  with `aseqdump -p 'KOMPLETE KONTROL M32'` while turning knobs and using both
  strips in host mode, after restoring MIDI mode, and after unplugging and
  reconnecting in host mode.
- [Gori's M32 notes][m32] describe 21 LED indices, with `0x00` off, `0x7c`
  dim and `0x7f` bright. Run `leds --dir crates/ff-kontrol/tests/fixtures/m32`
  and identify each lit button and level, including whether any 4-D LEDs light.
- [Gori's M32 notes][m32] describe an eight-byte screen header after `0xe0`
  followed by 256 pixel bytes. The starting variant uses the [A61 capture][a61]
  offsets and one byte per column of eight pixels. Run
  `screen --dir crates/ff-kontrol/tests/fixtures/m32`. If needed try
  `--inverted`, `--msb-top` or both. Confirm what lights, how it is oriented,
  and a repeat rate with no write errors using `--frames` and `--interval-ms`.

If input never arrives in host mode, or none of the sourced LED or screen
variants works, record the attempts here and stop the epic.

## A-series

*Unverified until the A61 check in e17s14.*

- [Komplementary Kontrol][komplementary] lists A25 `17cc:1730`, A49
  `17cc:1740` and A61 `17cc:1750`.
- [The kontrol-rs A49 capture][a49] reports 30-byte input and a 4-D dial
  counter at byte 28. It moves one step per change and wraps.
- [The A61 capture][a61] writes LED report `0x80` plus 21 bytes. It writes
  the screen as two 256-byte pixel payloads at page offsets 0 and 2.

## Licence

No reference code was copied. [Gori/my-kontrol][m32] and
[komplementary-kontrol][komplementary] are GPL-3.0. The [giulioz gist][a61]
provides no licence. [kontrol-rs][a49] is MIT and was used for facts only.

[m32]: https://github.com/Gori/my-kontrol/blob/main/docs/hardware/m32.md
[komplementary]: https://github.com/hugovangalen/komplementary-kontrol
[a49]: https://github.com/UncleAndy/kontrol-rs/blob/master/doc/Captured_Codes.md
[a61]: https://gist.github.com/giulioz/7c0d43d97477194a3e18bed37e4e992f
