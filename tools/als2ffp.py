#!/usr/bin/env python3
"""Convert a local Ableton Live 11 arrangement into a Fast Forward project."""

import argparse
from bisect import bisect_right
from collections import defaultdict
from decimal import Decimal, InvalidOperation, ROUND_HALF_UP
import gzip
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import unicodedata
import xml.etree.ElementTree as ET


PPQ = 960
PREP_RATE = 48000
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


def curve_at(points, time, extrapolate=False):
    i = bisect_right(points, (time, math.inf))
    if not extrapolate and (i == 0 or i == len(points)):
        return points[max(0, i - 1)][1]
    i = clamp(i, 1, len(points) - 1)
    a, left = points[i - 1]
    b, right = points[i]
    return left + (right - left) * (time - a) / (b - a)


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


FORMATS = {".wav": "wav", ".flac": "flac", ".mp3": "mp3", ".m4a": "mov", ".mp4": "mov",
           ".aif": "aiff", ".aiff": "aiff", ".aifc": "aiff", ".ogg": "ogg", ".opus": "ogg"}


def name_key(name):
    return "".join(unicodedata.normalize("NFC", name).casefold().split())


def run(*command):
    result = subprocess.run(command, capture_output=True, text=True, errors="replace", timeout=600)
    if result.returncode:
        raise ValueError(f"{command[0]}: {result.stderr.strip() or result.stdout.strip() or result.returncode}")
    return result.stdout


def media_input(path):
    # A fixed demuxer and the local-file protocol exclude playlists and network inputs.
    demuxer = FORMATS[path.suffix.lower()]
    external = ["-enable_drefs", "0", "-use_absolute_path", "0"] if demuxer == "mov" else []
    return ["-protocol_whitelist", "file", "-f", demuxer, *external]


class Media:
    def __init__(self, args, stage):
        self.roots = tuple(dict.fromkeys(p.resolve() for p in [args.project_dir, *args.search_dirs]))
        self.bundle = "live-" + hashlib.sha256(args.name.encode()).hexdigest()[:16]
        self.stage = stage
        self.index = None
        self.durations, self.prepared = {}, {}

    def allowed(self, path):
        if path.suffix.lower() not in FORMATS:
            return None
        try:
            resolved = path.resolve(strict=True)
        except (OSError, RuntimeError):
            return None
        if (any(resolved.is_relative_to(root) for root in self.roots)
                and resolved.suffix.lower() in FORMATS and resolved.is_file()):
            return resolved
        return None

    def candidates(self, base):
        if self.index is None:
            self.index = defaultdict(list)
            for root in self.roots:
                if not root.is_dir():
                    raise ValueError(f"media search directory does not exist: {root}")
                for directory, dirs, files in os.walk(root):
                    dirs[:] = sorted(d for d in dirs if not d.startswith("."))
                    for file in sorted(files):
                        path = Path(directory, file)
                        if path.suffix.lower() in FORMATS:
                            self.index[name_key(path.stem)].append(path)
        return self.index[name_key(base.stem)]

    def duration(self, path):
        if path not in self.durations:
            try:
                result = json.loads(run("ffprobe", "-v", "error", *media_input(path),
                                        "-select_streams", "a:0", "-show_entries",
                                        "stream=duration:format=duration", "-of", "json", path))
                stream, = result["streams"]
                duration = dec(stream.get("duration") or result["format"]["duration"])
                self.durations[path] = duration if duration > 0 else None
            except (ValueError, KeyError, InvalidOperation):
                self.durations[path] = None
        return self.durations[path]

    def locate(self, clip, issue):
        ref = clip.find("SampleRef/FileRef")
        stored = Path(val(ref, "Path", "").replace("\\", "/"))
        rel = Path(val(ref, "RelativePath", "").replace("\\", "/"))
        base = stored if stored.name else rel
        frames = num(clip, "SampleRef/DefaultDuration")
        rate = num(clip, "SampleRef/DefaultSampleRate")
        expected = frames / rate if frames > 0 and rate > 0 else None
        size = num(ref, "OriginalFileSize")
        safe_relative = bool(rel.name) and not rel.is_absolute() and ".." not in rel.parts
        direct = [root / rel for root in self.roots] if safe_relative else []
        tolerance = Decimal("0.05")
        if stored.is_absolute():
            direct.append(stored)

        def match(paths, substitute=False, exact=False):
            found = {}
            for item in paths:
                path = self.allowed(item)
                if path is None or (duration := self.duration(path)) is None:
                    continue
                difference = abs(duration - expected) if expected is not None else 0
                if difference <= tolerance or (exact and difference <= Decimal("0.25")
                        and path.suffix.lower() in {".mp3", ".m4a", ".mp4", ".ogg", ".opus"}
                        and path.stat().st_size == size):
                    found[path] = duration
            if len(found) > 1:
                issue("ambiguous", f"{base.name}: {', '.join(map(str, sorted(found)))}")
            elif found:
                path, duration = next(iter(found.items()))
                if substitute:
                    issue("substituted", f"{base.name} -> {path} (matched recorded duration)")
                elif expected is not None and abs(duration - expected) > tolerance:
                    issue("adjusted", f"{path.name}: exact path and byte size match; "
                          f"decoder reports {duration:.3f} s instead of {expected:.3f} s")
            return found

        if found := match(direct, exact=True):
            return next(iter(found)) if len(found) == 1 else None
        candidates = self.candidates(base) if base.name else []
        same = [p for p in candidates if name_key(p.name) == name_key(base.name)]
        if found := match(same):
            return next(iter(found)) if len(found) == 1 else None
        if expected is not None and (found := match([p for p in candidates if p not in same], substitute=True)):
            return next(iter(found)) if len(found) == 1 else None
        issue("missing", f"{base.name or '(no filename)'}: no matching audio in the search roots"
                         + (f" ({float(expected):g} s expected)" if expected is not None else ""))
        return None

    def prepare(self, source, warp, spb, baked_pitch, varispeed_rate):
        warped = bool(warp)
        zero = curve_at(warp, 0, extrapolate=True) if warped else 0
        # Measure every marker against the 1:1 mapping, not just the first and last.
        stretch = any(abs((beat - zero) * spb - sec) > Decimal("0.00001") for sec, beat in warp)
        key = source, warp if stretch else (), spb, baked_pitch, varispeed_rate
        if key not in self.prepared:
            file = self.stage / f"media-{len(self.prepared) + 1:04}.wav"
            audio = self.stage / "decoded.wav" if stretch or baked_pitch else file
            rate = PREP_RATE
            if varispeed_rate is not None:
                filters = ["-af", f"aresample={rate},asetrate={varispeed_rate},aresample={rate}"]
            else:
                filters = ["-ar", str(rate)] if audio != file else []
            run("ffmpeg", "-nostdin", "-v", "error", "-y", *media_input(source), "-i", source,
                "-map", "0:a:0", "-map_metadata", "-1", "-map_chapters", "-1", "-c:a", "pcm_f32le", *filters, audio)
            if audio != file:
                self.durations.pop(audio, None)
                duration = self.duration(audio)
                if duration is None:
                    raise ValueError("could not read the decoded WAV duration")
                command = ["rubberband", "-2" if stretch else "-3", "-q"]
                if stretch:
                    target = (curve_at(warp, duration, extrapolate=True) - zero) * spb
                    if not duration / 32 <= target <= duration * 32:
                        raise ValueError("warp exceeds the supported stretch ratio")
                    timemap = self.stage / "warp.map"
                    last = (0, 0)
                    with timemap.open("w", encoding="ascii") as handle:
                        for sec, beat in warp:
                            x, y = round(sec * rate), round((beat - zero) * spb * rate)
                            if last[0] < x < round(duration * rate) and last[1] < y < round(target * rate):
                                handle.write(f"{x} {y}\n")
                                last = x, y
                    command += ["-D", str(float(target))]
                    if last != (0, 0):
                        command += ["-M", timemap]
                if baked_pitch:
                    command += ["-p", str(baked_pitch / 100)]
                run(*command, audio, file)
            self.durations.pop(file, None)
            duration = self.duration(file)
            if duration is None:
                raise ValueError("could not read the prepared WAV duration")
            self.prepared[key] = (f"audio/{self.bundle}/{file.name}", duration)
        return *self.prepared[key], zero

    def publish(self, project, data):
        target = project.parent / "audio" / self.bundle
        files = sorted({self.stage / Path(clip["audio"]["file"]).name for track in data["tracks"]
                        for clip in track["clips"] if clip["audio"] is not None})
        if files:
            if target.parent.is_symlink():
                raise ValueError("output audio directory must not be a symlink")
            target.parent.mkdir(exist_ok=True)
            target.mkdir()
        try:
            for file in files:
                file.rename(target / file.name)
            os.link(self.stage / project.name, project)
        except OSError:
            if files:
                shutil.rmtree(target)
            raise


class Arrangement:
    def __init__(self, args, stage):
        self.args = args
        self.media = Media(args, stage)
        self.next_id = dict(track=1, clip=1, note=1, **{"return": 1})
        self.report = {"status": "failed", "tracks": [], "issues": []}

    def assign_patches(self, project, data):
        if not self.args.patch_map:
            return
        mapping = json.loads(self.args.patch_map.read_text(encoding="utf-8"))
        if not isinstance(mapping, dict) or any(not isinstance(v, str) or not v.strip() for v in mapping.values()):
            raise ValueError("patch map must be a JSON object from Live track IDs to patch references")
        notes = {t["id"] for t in data["tracks"] if t["kind"] == "notes"}
        for row in self.report["tracks"]:
            source, track = row["source_track_id"], row["track_id"]
            if track in notes and source in mapping:
                patch = mapping.pop(source)
                run(os.environ.get("FAST_FORWARD", "fast-forward"), "-p", project, "track", "patch", "--", track, patch)
                self.issue("substituted", source, f"assigned local patch {patch}")
            elif track in notes:
                self.issue("unsupported", source, "unassigned instrument; notes use a silent patch")
        if mapping:
            raise ValueError(f"patch map IDs are not Live MIDI tracks: {', '.join(sorted(mapping))}")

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

    def note_pass(self, notes, start, end, position, issue):
        for time, duration, pitch, velocity in notes:
            onset = start + (time - position)
            if start <= onset < end:
                left, right = tick(onset), tick(min(onset + duration, end))
                if right <= left or not (0 <= pitch <= 127 and 1 <= velocity <= 127):
                    issue("dropped", "note cannot be represented on the Fast Forward grid")
                    continue
                yield {"id": self.new_id("note"), "pitch": pitch, "vel": velocity,
                       "start": left / PPQ, "length": (right - left) / PPQ}

    def audio_passes(self, clip, start, end, issue):
        source = self.media.locate(clip, issue)
        if source is None:
            return
        gain = db(num(clip, "SampleVolume", "1"))
        if gain != clamp(gain, -60, 12):
            issue("unsupported", "clip gain limited to the Fast Forward range")
        try:
            warped = val(clip, "IsWarped") == "true"
            warp = tuple(sorted((dec(w.attrib["SecTime"]), dec(w.attrib["BeatTime"]))
                                for w in clip.findall("WarpMarkers/WarpMarker"))) if warped else ()
            if warped and (len(warp) < 2 or any(x >= a or y >= b for (x, y), (a, b) in zip(warp, warp[1:]))):
                raise ValueError("warp needs at least two increasing time/beat markers")
            pitch = round(100 * num(clip, "PitchCoarse") + num(clip, "PitchFine"))
            if abs(pitch) > 4900:
                raise ValueError("clip pitch exceeds the Live range")
            baked = pitch if warped and abs(pitch) > 1200 else 0
            varispeed_rate = round(PREP_RATE * 2 ** (pitch / 1200)) if not warped and pitch else None
            speed = Decimal(varispeed_rate) / PREP_RATE if varispeed_rate is not None else 1
            file, duration, zero = self.media.prepare(source, warp, self.spb, baked, varispeed_rate)
            if baked:
                issue("substituted", f"baked {pitch} cents of clip pitch into the WAV")
            if varispeed_rate is not None:
                issue("substituted", f"resampled unwarped audio for {pitch} cents of transposition")
            if warped:
                issue("unsupported", "Live warp algorithm not reproduced; preserved marker timing")
            for left, right, position in segments(clip, start, end, 1 if warped else self.spb * speed):
                offset = (position - zero) * self.spb if warped else position / speed
                if offset < 0:
                    issue("dropped", "leading silence before the source file")
                    left -= offset / self.spb
                    offset = 0
                if left >= right or offset >= duration:
                    issue("dropped", "clip pass falls outside the source file")
                    continue
                yield left, right, {"file": file, "seconds": float(duration), "offset": float(offset),
                                    "gain_db": clamp(gain, -60, 12), "pitch_cents": pitch - baked if warped else 0,
                                    "source_tempo": float(60 / self.spb) if warped else None}
        except (ValueError, subprocess.TimeoutExpired) as error:
            issue("dropped", f"could not prepare audio: {error}")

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
            def issue(category, detail):
                self.issue(category, track_id, detail, clip_id)

            if clip.findall("Envelopes/Envelopes/*"):
                issue("unsupported", "clip envelopes")
            if audio:
                if any(num(clip, f"Fades/Fade{edge}Length") > 0 for edge in ("In", "Out")):
                    issue("unsupported", "clip fades or crossfades")
                passes = ((a, b, data, []) for a, b, data in self.audio_passes(clip, start, end, issue))
            else:
                source_notes = sorted(self.notes(clip))
                passes = ((a, b, None, self.note_pass(source_notes, a, b, pos, issue))
                          for a, b, pos in segments(clip, start, end, 1))
            for left, right, data, notes in passes:
                a, b = tick(left), tick(right)
                if a == b:
                    self.issue("dropped", track_id, "clip pass is shorter than one tick", clip_id)
                    continue
                yield {"id": self.new_id("clip"), "start": a / PPQ, "length": (b - a) / PPQ,
                       "span_ticks": b - a, "audio": data, "notes": list(notes)}

    def project(self, live):
        master = live.find("MasterTrack")
        if master is None:
            raise ValueError("Live set is missing MasterTrack")
        tempo = num(master, "DeviceChain/Mixer/Tempo/Manual", "120")
        if not 20 <= tempo <= 400:
            raise ValueError("tempo must be from 20 to 400 BPM")
        self.spb = 60 / tempo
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
            while True:
                group_id = val(parent, "TrackGroupId", "-1")
                default = "AudioOut/GroupTrack" if group_id != "-1" else "AudioOut/Master"
                output = val(parent, "DeviceChain/AudioOutputRouting/Target", default)
                if output != "AudioOut/GroupTrack":
                    if output != "AudioOut/Master":
                        self.issue("unsupported", source_id, "custom audio output routing not translated")
                    break
                if group_id not in groups or group_id in seen:
                    self.issue("unsupported", source_id, "missing or cyclic parent group")
                    break
                seen.add(group_id)
                levels.append(group_mix[group_id])
                parent = groups[group_id]
            volume, pan, muted, automation = self.mix(source_id, levels)
            if not audio:
                patches = [{"name": SILENT, "blocks": [], "cables": []}]
                if not self.args.patch_map:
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
    parser.add_argument("--patch-map", type=Path, help="local JSON mapping Live MIDI track IDs to FF patch references")
    args = parser.parse_intermixed_args()
    if args.name in ("", ".", "..") or any(c in args.name for c in "/\\\0"):
        parser.error("NAME must be a single filename component")
    project = args.out_dir / f"{args.name}.ffp"
    manifest = args.out_dir / f"{args.name}.manifest.json"
    errors = (OSError, ValueError, ET.ParseError, InvalidOperation, KeyError, subprocess.TimeoutExpired)
    try:
        args.out_dir.mkdir(parents=True, exist_ok=True)
        if any(path.exists() or path.is_symlink() for path in (project, manifest)):
            raise ValueError("project or manifest already exists; choose a new output name")
        with TemporaryDirectory(prefix=".als2ffp-", dir=args.out_dir) as directory:
            stage = Path(directory).resolve()
            arrangement = Arrangement(args, stage)
            try:
                data = arrangement.project(load_set(args.set))
                staged = stage / project.name
                write_json(staged, data)
                arrangement.assign_patches(staged, data)
                arrangement.media.publish(project, data)
                arrangement.report["status"] = "converted"
            except errors as error:
                arrangement.issue("error", None, str(error))
                raise
            finally:
                write_json(manifest, arrangement.report)
    except errors as error:
        print(f"als2ffp: {error}", file=sys.stderr)
        return 1
    print(project)
    print(manifest)
    return 0


if __name__ == "__main__":
    sys.exit(main())
