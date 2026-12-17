#!/usr/bin/env python3
"""Convert a local Ableton Live 11 arrangement into a Fast Forward project."""

import argparse
from decimal import Decimal, InvalidOperation, ROUND_HALF_UP
import gzip
import json
from pathlib import Path
import sys
import xml.etree.ElementTree as ET


PPQ = 960


def val(node, path, default=None):
    field = node.find(path) if node is not None else None
    return field.get("Value", default) if field is not None else default


def dec(value):
    number = Decimal(value)
    if not number.is_finite() or abs(number) >= 10**12:
        raise ValueError("number outside supported range")
    return number


def num(node, path, default="0"):
    return dec(val(node, path, default))


def tick(beat):
    return int((beat * PPQ).to_integral_value(rounding=ROUND_HALF_UP))


def write_json(path, data):
    with path.open("x", encoding="utf-8") as file:
        json.dump(data, file, indent=2, ensure_ascii=True, allow_nan=False)
        file.write("\n")


class NoDTD(ET.TreeBuilder):
    def doctype(self, *_):
        raise ValueError("Live sets must not contain a document type declaration")


def load_set(path):
    with path.open("rb") as file:
        compressed = file.read(2) == b"\x1f\x8b"
        file.seek(0)
        with gzip.GzipFile(fileobj=file) if compressed else file as source:
            xml = ET.parse(source, parser=ET.XMLParser(target=NoDTD())).getroot()
    live = xml.find("LiveSet")
    if live is None or xml.tag != "Ableton":
        raise ValueError("not an Ableton Live set")
    version = xml.get("MinorVersion", "")
    if not version.startswith("11."):
        raise ValueError("expected a Live 11 set")
    return live


def segments(clip, start, end, units_per_beat):
    """Yield arrangement endpoints and the source coordinate of each pass."""
    loop_start = num(clip, "Loop/LoopStart")
    position = loop_start + num(clip, "Loop/StartRelative")
    if val(clip, "Loop/LoopOn") != "true":
        yield start, end, position
        return
    loop_end = num(clip, "Loop/LoopEnd")
    if loop_end <= max(loop_start, position):
        raise ValueError("invalid clip loop markers")
    if (end - start) * units_per_beat > (loop_end - loop_start) * 10000:
        raise ValueError("clip needs more than 10000 loop passes")
    edge = start + (loop_end - position) / units_per_beat
    yield start, min(edge, end), position
    period = (loop_end - loop_start) / units_per_beat
    index = 0
    while (left := edge + period * index) < end:
        index += 1
        yield left, min(edge + period * index, end), loop_start


class Arrangement:
    def __init__(self, args):
        self.args = args
        self.next_id = dict(track=1, clip=1, note=1, **{"return": 1})
        self.report = {"status": "failed", "tracks": [], "issues": []}

    def issue(self, category, track, detail, clip=None):
        row = {"category": category, "source_track_id": track, "detail": detail}
        if clip is not None:
            row["source_clip_id"] = clip
        self.report["issues"].append(row)

    def new_id(self, kind):
        value = self.next_id[kind]
        self.next_id[kind] += 1
        return f"{kind[0]}{value}"

    def notes(self, clip):
        for key_track in clip.findall("Notes/KeyTracks/KeyTrack"):
            key = int(val(key_track, "MidiKey", "-1"))
            for event in key_track.findall("Notes/MidiNoteEvent"):
                if event.get("IsEnabled") != "false":
                    velocity = int(dec(event.get("Velocity", "100")))
                    yield dec(event.attrib["Time"]), dec(event.attrib["Duration"]), key, velocity

    def note_pass(self, notes, start, end, position):
        for time, duration, pitch, velocity in notes:
            onset = start + (time - position)
            if start <= onset < end:
                left, right = tick(onset), tick(min(onset + duration, end))
                if right > left and 0 <= pitch <= 127 and 1 <= velocity <= 127:
                    yield {"id": self.new_id("note"), "pitch": pitch, "vel": velocity,
                           "start": left / PPQ, "length": (right - left) / PPQ}

    def clips(self, track, audio):
        track_id = track.get("Id")
        lane, tag = ("Sample", "AudioClip") if audio else ("ClipTimeable", "MidiClip")
        windows = []
        for clip in track.findall(f"DeviceChain/MainSequencer/{lane}/ArrangerAutomation/Events/{tag}"):
            clip_id = clip.get("Id")
            if val(clip, "Disabled") == "true":
                self.issue("dropped", track_id, "disabled arrangement clip", clip_id)
                continue
            start, end = num(clip, "CurrentStart"), num(clip, "CurrentEnd")
            if start < 0 or end <= start:
                self.issue("dropped", track_id, "invalid arrangement endpoints", clip_id)
                continue
            windows.append((start, end, clip))
        previous_end = 0
        for start, end, clip in sorted(windows, key=lambda window: window[0]):
            clip_id = clip.get("Id")
            if start < previous_end:
                self.issue("overlap", track_id, "enabled clips overlap in the source arrangement", clip_id)
                raise ValueError(f"overlapping clips on Live track {track_id}")
            previous_end = end
            if audio:
                self.issue("unsupported", track_id, "audio clip", clip_id)
                continue
            notes = sorted(self.notes(clip))
            for left, right, position in segments(clip, start, end, 1):
                a, b = tick(left), tick(right)
                if a == b:
                    self.issue("dropped", track_id, "clip pass is shorter than one tick", clip_id)
                    continue
                yield {"id": self.new_id("clip"), "start": a / PPQ, "length": (b - a) / PPQ,
                       "span_ticks": b - a, "audio": None,
                       "notes": list(self.note_pass(notes, left, right, position))}

    def project(self, live):
        mixer = live.find("MasterTrack/DeviceChain/Mixer")
        tempo = num(mixer, "Tempo/Manual", "120")
        if not 20 <= tempo <= 400:
            raise ValueError("tempo must be from 20 to 400 BPM")
        transport = live.find("Transport")
        loop_start = num(transport, "LoopStart")
        loop_end = loop_start + num(transport, "LoopLength", "16")
        tracks = []
        for track in live.findall("Tracks/*"):
            if track.tag not in ("MidiTrack", "AudioTrack"):
                self.issue("unsupported", track.get("Id"), track.tag)
                continue
            audio = track.tag == "AudioTrack"
            track_id = self.new_id("track")
            self.report["tracks"].append({"source_track_id": track.get("Id"), "track_id": track_id})
            tracks.append({"id": track_id, "name": val(track, "Name/EffectiveName", track_id),
                           "kind": "audio" if audio else "notes", "volume_db": 0, "pan": 0,
                           "muted": not audio, "soloed": False, "sends": [], "automation": [],
                           "patch": "init", "clips": list(self.clips(track, audio))})
        return {"format": "fast-forward", "format_version": 2, "name": self.args.name,
                "tempo": float(tempo), "loop": {"on": val(transport, "LoopOn") == "true",
                                                "start": tick(loop_start) / PPQ, "end": tick(loop_end) / PPQ},
                "master": {"volume_db": 0, "limiter": True, "limiter_gain_db": 0},
                "tracks": tracks, "returns": [], "patches": [], "next_id": self.next_id}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("set", type=Path)
    parser.add_argument("project_dir", type=Path)
    parser.add_argument("out_dir", type=Path)
    parser.add_argument("name")
    parser.add_argument("search_dirs", type=Path, nargs="*")
    args = parser.parse_args()
    if args.name in ("", ".", "..") or any(c in args.name for c in "/\\\0"):
        parser.error("NAME must be a single filename component")
    project = args.out_dir / f"{args.name}.ffp"
    manifest = args.out_dir / f"{args.name}.manifest.json"
    arrangement = Arrangement(args)
    try:
        args.out_dir.mkdir(parents=True, exist_ok=True)
        if any(path.exists() or path.is_symlink() for path in (project, manifest)):
            raise ValueError("project or manifest already exists; choose a new output name")
        try:
            write_json(project, arrangement.project(load_set(args.set)))
            arrangement.report["status"] = "converted"
        except (OSError, ValueError, ET.ParseError, InvalidOperation, KeyError) as error:
            arrangement.issue("error", None, str(error))
            raise
        finally:
            write_json(manifest, arrangement.report)
    except (OSError, ValueError, ET.ParseError, InvalidOperation, KeyError) as error:
        print(f"als2ffp: {error}", file=sys.stderr)
        return 1
    print(project)
    print(manifest)
    return 0


if __name__ == "__main__":
    sys.exit(main())
