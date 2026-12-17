"""Translate editable track automation and retain the undecoded Live envelopes."""

from decimal import Decimal
from math import log10, prod

from als2ffp_calibration import Calibration, native_targets, rules
from als2ffp_envelope import Envelope, numeric, sample


VOLUME = (-60, 6)
FADER_GATE_NOTE = "off or zero gain is limited to -60 dB, not silence, when represented by the fader"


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
                   "parameter_path_ids": [n.get("Id") for n in reversed(chain[:-1])],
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
        return self.signal(parameter, default, step)

    def signal(self, parameter, default, step=False):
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
        from als2ffp_mix import MixEffects

        self.project = project
        self.quantize, self.ppq = quantize, ppq
        self.sources = [SourceTrack(track) for track in live.findall("Tracks/*") + live.findall("MasterTrack")]
        self.by_id = {s.id: s for s in self.sources}
        self.tracks = {row["track_id"]: row["source_track_id"] for row in report["tracks"]}
        self.report = report
        self.output = report["automation"] = {"version": 1, "lanes": [], "envelopes": [], "counts": {}}
        self.group_routes = {}
        self.effects = MixEffects(live, self, report)

    def lane(self, track, target, signals, convert, bounds, tolerance, exponential=False, notes=(), knots=()):
        signals = list(signals)
        active = [s for s in signals if s.envelope is not None]
        if not active:
            return
        times = (time for signal in active for time in signal.times)

        def at(time, before=False):
            return convert([s.at(time, before) for s in signals])

        try:
            points, facts = sample(times, at, self.quantize, self.ppq, bounds, tolerance, exponential, knots)
        except ValueError as error:
            for s in active:
                s.row["reason"] = str(error)
            return
        owner_id = track.get("id", "master")
        track.setdefault("automation", []).append({"target": target, "enabled": True, "points": points})
        approximations = list(notes)
        if facts["sampled_points"] or any(s.envelope.curves for s in active):
            approximations.append("sampled curve or scale conversion")
        if facts["sampling_limited_segments"]:
            approximations.append("sampling limit reached before meeting tolerance; timing anchors retained")
        if facts["jumps"] > facts["jumps_at_start"]:
            approximations.append("one-tick transition for a jump")
        if facts["quantized_times"]:
            approximations.append("source times rounded to 960 PPQ")
        if facts["tick_collisions"]:
            approximations.append("source times share a tick; kept the last outgoing value")
        if facts["clipped"]:
            approximations.append("value limited to the Fast Forward target range")
        detail = {"owner": owner_id, "target": target, "points": len(points),
                  "source_duplicate_events": sum(s.envelope.duplicates for s in active),
                  "source_curves": sum(s.envelope.curves for s in active),
                  "approximations": approximations, **facts}
        self.output["lanes"].append(detail)
        for s in active:
            s.row["destinations"].append({"owner": owner_id, "target": target})
        return detail

    def ancestry(self, source):
        """Walk the audio output edges shared by the mixer and effect import."""
        if source in self.group_routes:
            return self.group_routes[source]
        levels = [source]
        while levels[-1].track.tag != "MasterTrack":
            track = levels[-1].track
            group_id = value(track, "TrackGroupId", "-1")
            default = "AudioOut/GroupTrack" if group_id != "-1" else "AudioOut/Master"
            routing = value(track, "DeviceChain/AudioOutputRouting/Target", default)
            if routing != "AudioOut/GroupTrack":
                if routing != "AudioOut/Master":
                    self.report["issues"].append({"category": "unsupported", "source_track_id": source.id,
                                                  "detail": "custom audio output routing not translated"})
                break
            group = self.by_id.get(group_id)
            if group is None or group.track.tag != "GroupTrack" or group in levels:
                self.report["issues"].append({"category": "unsupported", "source_track_id": source.id,
                                              "detail": "missing or cyclic parent group"})
                break
            levels.append(group)
        self.group_routes[source] = tuple(levels)
        return self.group_routes[source]

    @staticmethod
    def speaker_switches(track, levels, master=False):
        """Set constant mute states and return the switches that need a fader."""
        switches = []
        for level in levels:
            speaker = level.control(level.mixer, "Speaker", "true", step=True)
            states = {speaker.at(t) for t in (Decimal(0), *(t for t in speaker.times if t > 0))}
            if len(states) > 1 or master:
                switches.append(speaker)
            else:
                track["muted"] |= not next(iter(states))
                if speaker.row is not None:
                    speaker.row["destinations"].append({"owner": track["id"], "target": "muted"})
        return switches

    def mix(self, track, source):
        levels = self.ancestry(source)
        master = source.track.tag == "MasterTrack"
        faders = [s.control(s.mixer, "Volume", "1") for s in levels]
        switches = self.speaker_switches(track, levels, master)

        utilities = []
        for level in levels:
            for device in level.devices:
                if device.tag != "StereoGain" or value(device, "LegacyMode") == "true":
                    continue
                on = level.control(device, "On", "true", step=True)
                gain = level.control(device, "Gain", "1")
                mute = level.control(device, "Mute", "false", step=True)
                if not (on.base or on.at(Decimal(0)) or any(on.at(t) for t in on.times if t > 0)):
                    for signal in (on, gain, mute):
                        if signal.row is not None:
                            signal.row["reason"] = "Utility is bypassed throughout playback"
                    continue
                utilities.extend((on, gain, mute))

        eq_gains, eq_notes = self.effects.eq_gains(track, source)
        first_switch = len(faders)
        first_utility = first_switch + len(switches)
        first_eq = first_utility + len(utilities)

        def volume(values):
            if not all(values[first_switch:first_utility]):
                return decibels(0)
            devices = values[first_utility:first_eq]
            gain = prod((0 if mute else gain) if on else 1
                        for on, gain, mute in zip(devices[::3], devices[1::3], devices[2::3]))
            return decibels(prod(values[:first_switch]) * gain) + sum(values[first_eq:])

        notes = []
        if len(levels) > 1:
            notes.append("group faders and speakers flattened onto the track; there is no shared group bus")
        if utilities:
            notes.append("Utility gain folded into the fader; its original gain staging through effects and sends is not preserved")
        if switches or utilities:
            notes.append(FADER_GATE_NOTE)
        notes.extend(eq_notes)
        signals = faders + switches + utilities + eq_gains
        base = volume([s.base for s in signals])
        track["volume_db"] = max(VOLUME[0], min(VOLUME[1], base))
        if base != track["volume_db"] or utilities or (master and any(not s.base for s in switches)):
            self.report["issues"].append({"category": "approximation", "source_track_id": source.id,
                                          "detail": "; ".join(notes + (["base gain limited to the Fast Forward range"]
                                                                      if base != track["volume_db"] else []))})
        self.lane(track, "volume", signals, volume, VOLUME, 0.025, notes=notes)
        if not master:
            pan = source.control(source.mixer, "Pan", "0")
            track["pan"] = max(-1, min(1, pan.base))
            self.lane(track, "pan", [pan], lambda v: v[0], (-1, 1), 0.001)

    def apply(self, mapping=None):
        try:
            self.apply_mix()
            if mapping is not None:
                self.apply_mappings(mapping)
        finally:
            self.finish()

    def apply_mix(self):
        for track in self.project["tracks"]:
            source = self.by_id.get(self.tracks.get(track["id"]))
            if source is not None:
                self.mix(track, source)
        if (master := next((s for s in self.sources if s.track.tag == "MasterTrack"), None)) is not None:
            self.mix(self.project["master"], master)

    def apply_mappings(self, path):
        tracks = {self.tracks.get(t["id"]): t for t in self.project["tracks"]}
        used = set()
        discovery = {}
        for rule in rules(path):
            source_id = rule["source_track_id"]
            target = rule["target"]
            track = tracks.get(source_id)
            strip = self.by_id.get(source_id)
            if track is None or strip is None:
                raise ValueError(f"automation mapping track {source_id} was not imported")
            matches = [(parameter, row) for parameter, entries in strip.by_parameter.items() for row, _ in entries
                       if row["device"] is not None and row["device"]["id"] == rule["source_device_id"] and
                       row["parameter_name"] == rule["source_parameter_name"] and
                       ("source_target_id" not in rule or rule["source_target_id"] == row["automation_target_id"])]
            if len(matches) != 1:
                raise ValueError(f"automation mapping on track {source_id} for {rule['source_parameter_name']!r} "
                                 f"matched {len(matches)} envelopes; expected one")
            parameter, row = matches[0]
            if (source_id, target) in used or row["destinations"]:
                raise ValueError(f"duplicate automation mapping on track {source_id} for {target}")
            used.add((source_id, target))
            if source_id not in discovery:
                discovery[source_id] = native_targets(self.project, track)
            descriptor = discovery[source_id].get(target)
            if descriptor is None:
                raise ValueError(f"{target} is not an automatable native patch target on track {source_id}")
            if row["manual"] is None:
                row["reason"] = "missing source manual value for calibration"
                continue
            try:
                signal = strip.signal(parameter, row["manual"])
            except ValueError as error:
                row["reason"] = str(error)
                continue
            if signal.envelope is None:
                continue
            calibration = Calibration(rule, descriptor, signal.envelope.step)
            detail = self.lane(track, target, [signal], lambda v: calibration(v[0]), calibration.bounds,
                               calibration.tolerance, calibration.exponential,
                               notes=("scale approximated from locally supplied calibration anchors",),
                               knots=signal.envelope.crossings(calibration.x[1:-1]))
            if detail is not None:
                detail["calibration"] = {"interpolation": calibration.mode, "anchors": rule["calibration"],
                                         "unit": descriptor["unit"]}

    def finish(self):
        self.effects.apply()
        rows = [row for strip in self.sources for row in strip.rows]
        for row in rows:
            if row["destinations"]:
                row.pop("reason", None)
            row["status"] = "mapped" if row["destinations"] else "unmapped"
        self.output["envelopes"] = rows
        counts = self.output["counts"] = {"source_envelopes": len(rows),
                                         "source_events": sum(len(r["events"]) for r in rows),
                                         "editable_lanes": len(self.output["lanes"])}
        for status in ("mapped", "unmapped"):
            counts[f"{status}_envelopes"] = sum(r["status"] == status for r in rows)
            counts[f"{status}_events"] = sum(len(r["events"]) for r in rows if r["status"] == status)
