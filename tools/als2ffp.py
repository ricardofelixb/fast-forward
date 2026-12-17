#!/usr/bin/env python3
"""Convert a local Ableton Live 11 arrangement into a Fast Forward project."""

import argparse
from bisect import bisect_right
from decimal import Decimal, InvalidOperation, ROUND_HALF_UP
import gzip
import json
import math
from pathlib import Path
import sys
import xml.etree.ElementTree as ET


PPQ = 960
SILENT = "unassigned-live-instrument"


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


def db(linear):
    return 20 * math.log10(max(float(linear), 1e-6))


def clamp(value, low, high):
    return max(low, min(high, value))


def curve_at(points, beat):
    i = bisect_right(points, (beat, math.inf))
    if i == 0 or i == len(points):
        return points[max(0, i - 1)][1]
    a, left = points[i - 1]
    b, right = points[i]
    return left + (right - left) * (beat - a) / (b - a)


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

    def mixer(self, track):
        """Read only mixer controls this layer can translate."""
        track_id = track.get("Id", "master")
        mixer = track.find("DeviceChain/Mixer")
        base = db(num(mixer, "Volume/Manual", "1"))
        pan = float(num(mixer, "Pan/Manual"))
        muted = val(mixer, "Speaker/Manual", "true") == "false"
        target = mixer.find("Volume/AutomationTarget") if mixer is not None else None
        events, other, approximated = [], 0, False
        for env in track.findall("AutomationEnvelopes/Envelopes/AutomationEnvelope"):
            lane = env.findall("Automation/Events/*")
            if target is not None and val(env, "EnvelopeTarget/PointeeId") == target.get("Id"):
                events.extend((dec(e.attrib["Time"]), db(dec(e.attrib["Value"])))
                              for e in lane if e.tag == "FloatEvent")
                approximated |= any(e.tag != "FloatEvent" or "CurveControl1X" in e.attrib for e in lane)
            else:
                other += bool(lane)
        points = {max(0, tick(time)): value for time, value in sorted(events, key=lambda e: e[0])}
        if approximated:
            self.issue("unsupported", track_id, "nonlinear or non-float volume automation reduced to breakpoints")
        if len(points) < len(events):
            self.issue("dropped", track_id, "volume events sharing a tick; kept the last event")
        if other:
            self.issue("unsupported", track_id, f"{other} non-volume automation envelopes")
        devices = track.findall("DeviceChain/DeviceChain/Devices/*")
        if devices:
            self.issue("unsupported", track_id, f"Live devices not translated: {', '.join(sorted({d.tag for d in devices}))}")
        if mixer is not None and any(num(s, "Send/Manual") != 0 for s in mixer.findall("Sends/TrackSendHolder")):
            self.issue("unsupported", track_id, "nonzero sends")
        if track.tag == "GroupTrack" and (pan or val(mixer, "SoloSink") == "true"):
            self.issue("unsupported", track_id, "group pan or solo")
        return base, pan, muted, sorted(points.items())

    def mix(self, track_id, levels):
        base = sum(m[0] for m in levels)
        points = sorted({b for m in levels for b, _ in m[3]})
        values = [sum(curve_at(m[3], b) if m[3] else m[0] for m in levels) for b in points]
        if any(v != clamp(v, -60, 6) for v in [base, *values]):
            self.issue("unsupported", track_id, "volume limited to the Fast Forward range")
        lane = [{"target": "volume", "enabled": True, "points": [
            {"beat": b / PPQ, "value": clamp(v, -60, 6)} for b, v in zip(points, values)]}] if points else []
        return clamp(base, -60, 6), clamp(levels[0][1], -1, 1), any(m[2] for m in levels), lane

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
        master = live.find("MasterTrack")
        tempo = num(master, "DeviceChain/Mixer/Tempo/Manual", "120")
        if not 20 <= tempo <= 400:
            raise ValueError("tempo must be from 20 to 400 BPM")
        transport = live.find("Transport")
        loop_start = num(transport, "LoopStart")
        loop_end = loop_start + num(transport, "LoopLength", "16")
        if tick(loop_start) < 0 or tick(loop_end) <= tick(loop_start):
            raise ValueError("invalid arrangement loop bounds")
        tracks, patches = [], []
        source = live.findall("Tracks/*")
        groups = {t.get("Id"): t for t in source if t.tag == "GroupTrack"}
        group_mix = {key: self.mixer(group) for key, group in groups.items()}
        for track in source:
            source_id = track.get("Id")
            if track.tag not in ("MidiTrack", "AudioTrack"):
                if track.tag != "GroupTrack":
                    self.issue("unsupported", source_id, track.tag)
                continue
            audio = track.tag == "AudioTrack"
            track_id = self.new_id("track")
            self.report["tracks"].append({"source_track_id": source_id, "track_id": track_id})
            levels, seen, parent = [self.mixer(track)], set(), track
            while (group_id := val(parent, "TrackGroupId", "-1")) != "-1":
                if group_id not in groups or group_id in seen:
                    self.issue("unsupported", source_id, "missing or cyclic parent group")
                    break
                seen.add(group_id)
                levels.append(group_mix[group_id])
                parent = groups[group_id]
            volume, pan, muted, automation = self.mix(source_id, levels)
            if not audio:
                patches = [{"name": SILENT, "blocks": [], "cables": []}]
                self.issue("unsupported", source_id, "unassigned instrument; notes use a silent patch")
            tracks.append({"id": track_id, "name": val(track, "Name/EffectiveName", track_id),
                           "kind": "audio" if audio else "notes", "volume_db": volume, "pan": pan,
                           "muted": muted, "soloed": val(track, "DeviceChain/Mixer/SoloSink") == "true",
                           "sends": [], "automation": automation,
                           "patch": "init" if audio else SILENT, "clips": list(self.clips(track, audio))})
        volume, _, _, automation = self.mix("master", [self.mixer(master)])
        return {"format": "fast-forward", "format_version": 2, "name": self.args.name,
                "tempo": float(tempo), "loop": {"on": val(transport, "LoopOn") == "true",
                                                "start": tick(loop_start) / PPQ, "end": tick(loop_end) / PPQ},
                "master": {"volume_db": volume, "automation": automation, "limiter": True, "limiter_gain_db": 0},
                "tracks": tracks, "returns": [], "patches": patches, "next_id": self.next_id}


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
