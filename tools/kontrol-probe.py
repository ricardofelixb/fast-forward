#!/usr/bin/env python3
"""Capture Komplete Kontrol M32 HID reports on Linux."""

import argparse
from contextlib import contextmanager
import math
import os
from pathlib import Path
import re
import select
import time

PRODUCTS = {0x1730, 0x1740, 0x1750, 0x1860}
MODES = {"host": bytes.fromhex("a0 03 04"), "midi": bytes.fromhex("a0 07 00")}
BUTTONS = (
    "shift scale arp undo quantize ideas loop metro tempo play rec stop "
    "preset-up preset-down page-left page-right browser plug-in track octave-down octave-up"
).split()
FORMATS = {
    **{name: ("in", 38, 0x01) for name in ("idle", "buttons", "knobs", "touch", "encoder")},
    "leds": ("out", 22, 0x80),
    "screen": ("out", 265, 0xE0),
}


def devices():
    for path in sorted(Path("/sys/class/hidraw").glob("*/device/uevent")):
        try:
            props = dict(line.split("=", 1) for line in path.read_text().splitlines() if "=" in line)
            _, vendor, product = (int(part, 16) for part in props["HID_ID"].split(":"))
        except (FileNotFoundError, KeyError, ValueError):
            continue
        if vendor == 0x17CC and product in PRODUCTS:
            yield Path("/dev") / path.parent.parent.name, product, props["HID_NAME"]


@contextmanager
def opened(node):
    fd = os.open(node, os.O_RDWR | os.O_NONBLOCK)
    try:
        yield fd
    finally:
        os.close(fd)


def find():
    for node, _, name in devices():
        try:
            with opened(node):
                access = "read/write"
        except OSError as error:
            access = f"no read/write: {error.strerror}"
        print(f"{node}\t{name}\t{access}")


def send(fd, report):
    if os.write(fd, report) != len(report):
        raise OSError(f"short HID write for report 0x{report[0]:02x}")


def read_report(fd, deadline):
    while (remaining := deadline - time.monotonic()) > 0:
        if not select.select([fd], [], [], remaining)[0]:
            return None
        try:
            report = os.read(fd, 4096)
        except BlockingIOError:
            continue
        if not report:
            raise OSError("HID device disconnected")
        return report
    return None


def listen(fd, seconds):
    start = time.monotonic()
    while (report := read_report(fd, start + seconds)) is not None:
        print(f"{(time.monotonic() - start) * 1000:9.3f} ms  {report.hex(' ')}", flush=True)


def header(name):
    direction, length, _ = FORMATS[name]
    return ["# model: M32", f"# direction: {direction}", f"# report-length: {length}"]


def save(directory, name, entries):
    if directory is None or not entries:
        return
    lines = header(name)
    for label, report in entries:
        lines.extend((f"# control: {label}", report.hex(" ")))
    directory.mkdir(parents=True, exist_ok=True)
    (directory / f"{name}.hex").write_text("\n".join(lines) + "\n", encoding="ascii")


def check(directory):
    paths = {path.stem: path for path in directory.glob("*.hex")}
    if paths.keys() != FORMATS.keys():
        raise ValueError(f"{directory}: expected {', '.join(FORMATS)}")
    for name, (_, length, report_id) in FORMATS.items():
        path = paths[name]
        lines = path.read_text(encoding="ascii").splitlines()
        if lines[:3] != header(name) or len(lines) < 5 or (len(lines) - 3) % 2:
            raise ValueError(f"{path}: expected M32 headers and labelled reports")
        for index in range(3, len(lines), 2):
            if not re.fullmatch(r"# control: [a-z0-9-]+ [a-z0-9-]+", lines[index]):
                raise ValueError(f"{path}:{index + 1}: expected a control label")
            line = lines[index + 1]
            if not re.fullmatch(r"[0-9a-fA-F]{2}( [0-9a-fA-F]{2})*", line):
                raise ValueError(f"{path}:{index + 2}: expected space-separated hex bytes")
            report = bytes.fromhex(line)
            if len(report) != length or report[0] != report_id:
                raise ValueError(f"{path}:{index + 2}: expected {length} bytes, ID 0x{report_id:02x}")
    print(f"Checked {len(paths)} fixtures")


def record(fd, directory):
    previous = None

    def capture(label, prompt, field, *, settle=False, target=None):
        nonlocal previous
        print(prompt, flush=True)
        end = deadline = time.monotonic() + 20
        changes = []
        while (report := read_report(fd, deadline)) is not None:
            if len(report) != 38 or report[0] != 0x01:
                continue
            before, previous = previous, report
            value = field(report)
            if value == (0 if before is None else field(before)):
                continue
            if target is not None and value != target:
                continue
            changes.append((label, report))
            if not settle:
                break
            # Wait for another step, but keep the 20-second overall limit.
            deadline = min(end, time.monotonic() + 1.2)
        if changes:
            return changes
        raise ValueError(f"{label}: no matching input within 20 seconds")

    def buttons(report):
        # The 4-D center press is above the eight touch bits.
        return int.from_bytes(report[1:6], "little") & 0x201FFFFFF

    def touches(report):
        return (int.from_bytes(report[1:6], "little") >> 25) & 0xFF

    pressed = []
    for button in BUTTONS:
        pressed += capture(f"{button} press", f"Press and hold {button}", buttons)
        released = capture(f"{button} release", f"Release {button}", buttons)
        pressed += released
        if button == "shift":
            save(directory, "idle", [("device idle", released[0][1])])
    save(directory, "buttons", pressed)

    knobs, touch = [], []
    for knob in range(1, 9):
        offset = 6 + (knob - 1) * 2
        name = f"knob-{knob}"
        knobs.append((f"{name} idle", previous))
        for action, prompt in (("right", "three steps right"), ("left", "three steps left"),
                               ("fast", "quickly clockwise")):
            knobs += capture(f"{name} {action}", f"Turn {name} {prompt}, then let go",
                             lambda report: report[offset:offset + 2], settle=True)

        def touched(report):
            return bool(touches(report) & (1 << (knob - 1)))

        touch += capture(f"{name} touch", f"Touch and hold {name} without turning it", touched, target=True)
        touch += capture(f"{name} untouch", f"Let go of {name}", touched, target=False)
    save(directory, "knobs", knobs)
    save(directory, "touch", touch)

    encoder = [("4d idle", previous)]
    for action in ("right", "left"):
        encoder += capture(f"4d {action}", f"Turn 4-D {action} one click",
                           lambda report: report[24] & 0x0F, settle=True)
    for action in ("up", "right", "left", "down", "press"):
        name = "4d-center" if action == "press" else f"4d-{action}"
        encoder += capture(f"{name} press", f"4-D: {action}, then hold", buttons)
        encoder += capture(f"{name} release", "Let go of 4-D", buttons)
    save(directory, "encoder", encoder)


def leds(fd, directory):
    off = bytes([0x80]) + bytes(21)
    entries = []
    try:
        for index in range(21):
            for value in (0x7C, 0x7E, 0x7F, 0):
                report = bytearray(off)
                report[1 + index] = value
                send(fd, report)
                print(f"LED index {index}, level 0x{value:02x}")
                while True:
                    seen = input("What is lit? Use 'off', 'dim NAME', 'bright NAME', or 'skip': ").split()
                    if seen in (["off"], ["skip"]) or (
                        len(seen) == 2 and seen[0] in {"dim", "bright"} and re.fullmatch(r"[a-z0-9-]+", seen[1])
                    ):
                        break
                    print("Use a lowercase button name with hyphens")
                if seen == ["off"] and value == 0 and not any(label == "all off" for label, _ in entries):
                    entries.append(("all off", off))
                elif len(seen) == 2 and value in (0x7C, 0x7F):
                    entries.append((f"{seen[1]} {seen[0]}", bytes(report)))
    finally:
        send(fd, off)
    save(directory, "leds", entries)


def screen(fd, directory, inverted, msb_top, frames, interval_ms):
    entries = []
    for page in (0, 2):
        pixels = bytearray()
        for y0 in range(8 * page, 8 * (page + 2), 8):
            for x in range(128):
                byte = 0
                for bit in range(8):
                    y = y0 + bit
                    if (x in (0, 127) or y in (0, 31) or (x < 8 and y < 8)) != inverted:
                        byte |= 1 << (7 - bit if msb_top else bit)
                pixels.append(byte)
        entries.append((f"screen page-{page}", bytes((0xE0, 0, 0, page, 0, 128, 0, 2, 0)) + pixels))
    start = time.monotonic()
    for frame in range(frames):
        for _, report in entries:
            send(fd, report)
        if frame + 1 < frames:
            time.sleep(interval_ms / 1000)
    print(f"Wrote {frames} frames in {time.monotonic() - start:.3f} s without a write error")
    if input("Do you see a lit border and a filled top-left block on a dark background? [y/N] ").lower() == "y":
        save(directory, "screen", entries)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("find")
    commands.add_parser("mode").add_argument("mode", choices=MODES)
    commands.add_parser("listen").add_argument("--seconds", type=float, default=20)
    for name in ("record", "check"):
        commands.add_parser(name).add_argument("directory", type=Path, metavar="DIR")
    commands.add_parser("leds").add_argument("--dir", dest="directory", type=Path)
    display = commands.add_parser("screen")
    display.add_argument("--dir", dest="directory", type=Path)
    display.add_argument("--inverted", action="store_true")
    display.add_argument("--msb-top", action="store_true")
    display.add_argument("--frames", type=int, default=1)
    display.add_argument("--interval-ms", type=int, default=50)
    args = parser.parse_args()
    if args.command == "find":
        return find()
    if args.command == "check":
        return check(args.directory)
    nodes = [node for node, product, _ in devices() if product == 0x1860]
    if len(nodes) != 1:
        parser.error("connect exactly one M32; use find to list devices")
    with opened(nodes[0]) as fd:
        match args.command:
            case "mode":
                send(fd, MODES[args.mode])
            case "listen":
                if not math.isfinite(args.seconds) or args.seconds <= 0:
                    parser.error("--seconds must be positive and finite")
                listen(fd, args.seconds)
            case "record":
                send(fd, MODES["host"])
                record(fd, args.directory)
            case "leds":
                leds(fd, args.directory)
            case "screen":
                if args.frames < 1 or args.interval_ms < 0:
                    parser.error("--frames must be positive and --interval-ms nonnegative")
                screen(fd, args.directory, args.inverted, args.msb_top, args.frames, args.interval_ms)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, EOFError) as error:
        raise SystemExit(f"kontrol-probe: {error}") from None
    except KeyboardInterrupt:
        raise SystemExit(130) from None
