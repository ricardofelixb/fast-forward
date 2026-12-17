"""Translate editable track automation and retain the undecoded Live envelopes."""

from math import log10

from als2ffp_envelope import Envelope, numeric, sample


VOLUME = (-60, 6)


def value(node, path, default=None):
    field = node.find(path) if node is not None else None
    return field.get("Value", default) if field is not None else default


def decibels(amplitude):
    if amplitude < 0:
        raise ValueError("negative linear gain")
    return 20 * log10(amplitude) if amplitude else -1e6


class SourceTrack:
    def __init__(self, track):
        self.track = track
        self.id = track.get("Id", "master" if track.tag == "MasterTrack" else None)
        self.mixer = track.find("DeviceChain/Mixer")
        self.devices = track.findall("DeviceChain/DeviceChain/Devices/*")
        self.rows = []
        self.by_parameter = {}
        parents = {child: node for node in track.iter() for child in node}
        targets = {}
        for node in track.iter():
            if node.tag in ("AutomationTarget", "ModulationTarget") and node.get("Id") is not None:
                targets.setdefault(node.get("Id"), []).append(node)
        for env in track.iter():
            if env.tag not in ("AutomationEnvelope", "ClipEnvelope"):
                continue
            ancestors = self.ancestors(env, parents)
            clip = next((n for n in ancestors if n.tag in ("MidiClip", "AudioClip")), None)
            target_id = value(env, "EnvelopeTarget/PointeeId")
            nodes = targets.get(target_id, [])
            if clip is None:
                nodes = [n for n in nodes if n.tag == "AutomationTarget"]
            parameter = parents[nodes[0]] if len(nodes) == 1 else None
            chain = [parameter, *self.ancestors(parameter, parents)] if parameter is not None else []
            device = next((n for n in chain if parents.get(n) is not None and parents[n].tag == "Devices"), None)
            param_name = None
            if chain:
                param_name = next((name for n in chain if (name := value(n, "ParameterName")) is not None),
                                  parameter.tag)
            events = env.findall("Automation/Events/*")
            row = {"source_track_id": self.id, "source_track_kind": track.tag,
                   "source_clip_id": clip.get("Id") if clip is not None else None,
                   "scope": "clip" if clip is not None or env.tag == "ClipEnvelope" else "arrangement",
                   "source_envelope_id": env.get("Id"), "automation_target_id": target_id,
                   "device": self.device_info(device), "parameter_name": param_name,
                   "parameter_id": next((pid for n in chain if (pid := value(n, "ParameterId")) is not None), None),
                   "parameter_path": [n.tag for n in reversed(chain[:-1])],
                   "manual": value(parameter, "Manual"),
                   "events": [{"type": e.tag, **e.attrib} for e in events], "destinations": [],
                   "reason": ("ambiguous target ID" if nodes and parameter is None else
                              "unknown target ID" if parameter is None else "no configured translation")}
            self.rows.append(row)
            if row["scope"] == "arrangement" and parameter is not None:
                self.by_parameter.setdefault(parameter, []).append((row, events))
            elif row["scope"] == "clip":
                row["reason"] = "clip-relative automation or modulation is not translated"

    @staticmethod
    def ancestors(node, parents):
        while node in parents:
            node = parents[node]
            yield node

    @staticmethod
    def device_info(device):
        if device is None:
            return None
        paths = ("AuPluginInfo/Name", "Vst3PluginInfo/Name", "VstPluginInfo/PlugName")
        name = next((name for path in paths if (name := value(device, f"PluginDesc/{path}"))), None)
        return {"type": device.tag, "id": device.get("Id"), "name": name or value(device, "UserName")}

    def control(self, owner, name, default, step=False):
        parameter = owner.find(name) if owner is not None else None
        manual = numeric(value(parameter, "Manual", default))
        rows = self.by_parameter.get(parameter, [])
        if len(rows) > 1:
            for row, _ in rows:
                row["reason"] = "multiple envelopes for one parameter"
            return Signal(manual)
        if rows:
            row, events = rows[0]
            try:
                return Signal(manual, Envelope(events, manual, step), row)
            except ValueError as error:
                row["reason"] = str(error)
        return Signal(manual)


class Signal:
    def __init__(self, base, envelope=None, row=None):
        self.base = base
        self.envelope = envelope
        self.row = row
        self.times = envelope.times if envelope else ()

    def at(self, time, before=False):
        return self.envelope.at(time, before) if self.envelope else self.base


class Automation:
    def __init__(self, live, project, report, quantize, ppq):
        self.project = project
        self.quantize, self.ppq = quantize, ppq
        self.sources = [SourceTrack(track) for track in live.findall("Tracks/*") + live.findall("MasterTrack")]
        self.tracks = {row["source_track_id"]: row["track_id"] for row in report["tracks"]}
        self.output = report["automation"] = {"version": 1, "lanes": [], "envelopes": [], "counts": {}}

    def lane(self, track, target, signals, convert, bounds, tolerance, exponential=False, notes=()):
        signals = list(signals)
        active = [s for s in signals if s.envelope is not None]
        if not active:
            return
        times = (time for signal in active for time in signal.times)

        def at(time, before=False):
            return convert([s.at(time, before) for s in signals])

        try:
            points, facts = sample(times, at, self.quantize, self.ppq, bounds, tolerance, exponential)
        except ValueError as error:
            for s in active:
                s.row["reason"] = str(error)
            return
        owner_id = track.get("id", "master")
        track.setdefault("automation", []).append({"target": target, "enabled": True, "points": points})
        approximations = list(notes)
        if facts["sampled_points"] or any(s.envelope.curves for s in active):
            approximations.append("sampled curve or scale conversion")
        if facts["jumps"]:
            approximations.append("one-tick transition for a jump")
        if facts["quantized_times"]:
            approximations.append("source times rounded to 960 PPQ")
        if facts["tick_collisions"]:
            approximations.append("source times share a tick; kept the last outgoing value")
        if facts["clipped"]:
            approximations.append("value limited to the Fast Forward target range")
        self.output["lanes"].append({"owner": owner_id, "target": target, "points": len(points),
                                     "approximations": approximations, **facts})
        for s in active:
            s.row["destinations"].append({"owner": owner_id, "target": target})

    def apply(self):
        by_id = {s.id: s for s in self.sources}
        for track in self.project["tracks"]:
            source_id = next((sid for sid, tid in self.tracks.items() if tid == track["id"]), None)
            if source_id in by_id:
                strip = by_id[source_id]
                volume = strip.control(strip.mixer, "Volume", "1")
                self.lane(track, "volume", [volume], lambda v: decibels(v[0]), VOLUME, 0.025)
        rows = [row for strip in self.sources for row in strip.rows]
        for row in rows:
            if row["destinations"]:
                row.pop("reason", None)
            row["status"] = "mapped" if row["destinations"] else "unmapped"
        self.output["envelopes"] = rows
        self.output["counts"] = {"source_envelopes": len(rows), "source_events": sum(len(r["events"]) for r in rows),
                                 "mapped_envelopes": sum(r["status"] == "mapped" for r in rows),
                                 "unmapped_envelopes": sum(r["status"] == "unmapped" for r in rows),
                                 "editable_lanes": len(self.output["lanes"])}
