# Komplete Kontrol HID protocol

## M32 bench result

- *Measured:* Linux enumerated a Native Instruments KOMPLETE KONTROL M32 as
  `17cc:1860`, USB revision `0045`. The installed udev rule gave the active
  user read/write access. A MIDI identity request `f0 7e 7f 06 01 f7`
  returned `f0 7e 7f 06 02 00 21 09 60 18 20 00 05 04 00 00 f7`.
  [Gori's firmware notes][m32] associate this device revision with a version
  screen reading `0.4.5`. That screen was not read on this unit.
- *Measured from the HID descriptor:* input report `0x01` is 38 bytes including
  the report ID. Output reports `0x80`, `0xa0` and `0xe0` are 22, 3 and 265
  bytes including the ID, respectively.
- *Measured:* `mode host` and `mode midi` each wrote all 3 bytes. An idle
  10-second listen in host mode and 2-second listen in MIDI mode returned no
  reports. No controls were moved. [Gori's notes][m32] describe `0x01` as sent
  on change, so idle silence does not test whether buttons or knobs work.
- *Measured:* `leds` wrote all 84 index/level combinations for indices 0–20
  and values `00`, `7c`, `7e` and `7f`, then wrote all zero levels. No write
  returned an error or a short count.
- *Measured:* `screen` wrote 20 frames per variant with a 50 ms pause between
  frames.
  The four variants crossed bit 0 or bit 7 at top with inverted or non-inverted
  pixels. Each run wrote 40 reports of 265 bytes in about 2.51 s, roughly 8
  frames/s including write time, with no errors or short counts. A final
  `mode midi` write succeeded.

The writes show that Linux accepts the reports. They do not show what the
keyboard rendered. The M32 control and visual checks move to e17s14. No
hardware fixtures were recorded in this story.

## M32 input layout

Offsets include the report ID at byte 0. Bit 0 of the flags is the low bit of
byte 1. The assignments below are *unverified on this M32 until e17s14*.

| Button | HID bit | Source for provisional assignment |
| --- | ---: | --- |
| `shift` | 0 | [M32 firmware][m32] |
| `scale` | 1 | [A-series mapping][a-buttons] |
| `arp` | 2 | [A-series mapping][a-buttons] |
| `undo` | 3 | [A-series mapping][a-buttons] |
| `quantize` | 4 | [A-series mapping][a-buttons] |
| `ideas` | 5 | [A-series mapping][a-buttons] |
| `loop` | 6 | [A-series mapping][a-buttons] |
| `metro` | 7 | [A-series mapping][a-buttons] |
| `tempo` | 8 | [A-series mapping][a-buttons] |
| `play` | 9 | [A-series mapping][a-buttons] |
| `rec` | 10 | [A-series mapping][a-buttons] |
| `stop` | 11 | [A-series mapping][a-buttons] |
| `preset-up` | 12 | [A-series mapping][a-buttons] |
| `preset-down` | 13 | [A-series mapping][a-buttons] |
| `page-left` | 14 | [M32 firmware][m32], [A49 capture][a49] |
| `page-right` | 15 | [M32 firmware][m32], [A49 capture][a49] |
| `browser` | 16 | [A-series mapping][a-buttons] |
| `plug-in` | 17 | [A-series mapping][a-buttons] |
| `track` | 18 | [A-series mapping][a-buttons] |
| `octave-down` | 19 | [M32 firmware][m32] |
| `octave-up` | 20 | [M32 firmware][m32] |
| `4d-up` | 21 | [A49 capture][a49] |
| `4d-left` | 22 | [A49 capture][a49] |
| `4d-right` | 23 | [A49 capture][a49] |
| `4d-down` | 24 | [A49 capture][a49] |
| `4d-center` | 33 | [M32 firmware inference][m32], [A49 capture][a49] |

[M32 firmware notes][m32] put knob touches 1–8 at bits 25–32 and knob
positions in little-endian pairs at bytes 6–7, 8–9, 10–11, 12–13, 14–15,
16–17, 18–19 and 20–21. Each firmware step adds or subtracts 8, and a larger
sampled movement can batch multiple steps. The notes describe wrap in
0–998, while the descriptor allows 0–999. The [A49 capture][a49] recorded
999 → 8 on wrap. Check the M32's physical movement per step, fast-turn
behavior and wrap endpoints before treating them as measured.

The [M32 firmware][m32] puts the 4-D turn counter in the low nibble of byte
24, wrapping at 16. It counts quadrature edges. The [A-series decoder][a-dial]
treats increases as clockwise. M32 direction and counts per click still need
checking.

## M32 LEDs and screen

These are reference layouts, *unverified visually on this M32 until e17s14*.

- The [M32 firmware notes][m32] describe `0x80` followed by 21 LED levels.
  `0x00` is off, `0x7c` dim and `0x7f` bright. `0x7e` is an alternate
  candidate from the [A61 example][a61]. Use the button bit in the table as
  the provisional LED index for bits 0–20. The firmware notes establish
  that match only for indices 14, 15, 19 and 20 and infer it for the rest.
  The same 21-index map has no 4-D LED entry.
- The [M32 firmware][m32] describes an eight-byte header and 256 pixel
  bytes after report ID `0xe0`. The [A61 example][a61] gives the header
  `e0 00 00 pp 00 80 00 02 00` with page offsets `pp = 00` and `02`. Two
  writes make a 128×32 frame. The [A-series display notes][a-screen] describe
  each page as 128 columns from left to right, each byte covering eight rows
  with bit 0 at the top. Page 0 is at the top. Start with inverted pixels,
  one for dark and zero for lit, as in the [M32 firmware notes][m32] and the
  [A-series display notes][a-screen]. The A61 example describes the opposite
  polarity. Successful write counts do not settle that difference.

## M32 routing

Per the [M32 firmware notes][m32], `a0 03 04` routes knob turns to HID instead
of MIDI CC and leaves the pitch and modulation strips and pedal on MIDI.
`a0 07 00` restores MIDI routing for all three groups. The notes describe the
boot default as MIDI. Whether a replug restores MIDI, knobs stop and resume
CC, and strips stay on MIDI during host mode is *unverified on this unit
until e17s14*.

## Hands-on capture in e17s14

Run these from the repository root. First use `mode host` and `listen` while
pressing Play and turning knob 1. In a second terminal, run
`aseqdump -p 'KOMPLETE KONTROL M32'` and use both strips and the knobs in host
mode, after `mode midi`, and after a replug from host mode. Turn a knob far
enough to capture wrap. The probe's capture commands are:

```sh
fixtures=crates/ff-kontrol/tests/fixtures/m32
python3 -I tools/kontrol-probe.py record "$fixtures"
python3 -I tools/kontrol-probe.py leds --dir "$fixtures"
python3 -I tools/kontrol-probe.py screen --dir "$fixtures" --inverted --frames 20 --interval-ms 50
python3 -I tools/kontrol-probe.py mode midi
```

Start the LED and screen checks in host mode. For LEDs, name what lights and
check whether the 4-D encoder ever lights. For the screen, confirm a lit
border and a filled top-left block on a dark background. If needed, rerun
with `--msb-top`, without `--inverted`, or with both changes. If actuated
controls produce no host-mode reports, or no sourced LED or screen variant
works, record the attempts here. Do not label an accepted write as a capture
unless someone saw the result.

After collecting all seven files, update the provisional mappings from the
captures and remove the `#[ignore]` marker from `tests/fixtures.rs`.

```sh
python3 -I tools/kontrol-probe.py check "$fixtures"
cargo nextest run --locked -p ff-kontrol --test fixtures
```

## Manual check

- 2026-12-10, M32 (`17cc:1860`): USB device revision `0045`, consistent
  with firmware `0.4.5` per the bench notes above; the version screen has
  not been read. `controller setup` reported that the rule was already
  installed and the device was accessible. The ignored `controller_device`
  smoke test passed: all HID writes completed in host mode and on restore.
  A separate `serve --no-audio` run reported the M32 connected and accepted
  CLI play, stop and quit. Neither run verified the LEDs, screen or physical
  controls. The numbered musician checks in the e17s14 story are still pending
  in both the window and `serve`.
- A61: not yet connected

## A-series

*Unverified until the A61 check in e17s14.*

- A25 `17cc:1730` is listed in the [Komplementary Kontrol rule][a-rule],
  A49 `17cc:1740` in the [A49 capture][a49] and A61 `17cc:1750` in the
  [A61 example][a61].
- The [A49 capture][a49] reports 30-byte input and a 4-D dial at byte 28.
  The [A-series decoder][a-dial] treats each change as one step and wraps
  at 0/15. Do not infer a 0/255 wrap from the field's byte width.
- The [A61 example][a61] writes LED report `0x80` plus 21 bytes and the
  screen in two 256-byte pixel payloads at page offsets 0 and 2. The
  [A-series display notes][a-screen] document the pixel order and inversion.

## Licence

No reference code was copied. [Gori/my-kontrol][m32] and
[komplementary-kontrol][komplementary] are GPL-3.0. The [giulioz gist][a61]
provides no licence. [kontrol-rs][a49] is MIT and was used for facts only.

[m32]: https://github.com/Gori/my-kontrol/blob/main/docs/hardware/m32.md
[komplementary]: https://github.com/hugovangalen/komplementary-kontrol
[a-rule]: https://github.com/hugovangalen/komplementary-kontrol/blob/master/udev/55-komplete-kontrol.rules
[a-buttons]: https://github.com/hugovangalen/komplementary-kontrol/blob/master/src/button_names.c
[a49]: https://github.com/UncleAndy/kontrol-rs/blob/master/doc/Captured_Codes.md
[a-dial]: https://github.com/UncleAndy/kontrol-rs/blob/master/src/engine.rs
[a-screen]: https://github.com/UncleAndy/kontrol-rs/blob/master/src/screen.rs
[a61]: https://gist.github.com/giulioz/7c0d43d97477194a3e18bed37e4e992f
