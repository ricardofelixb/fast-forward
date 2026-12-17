"""Translate the Live mixer features that have editable native destinations."""

from als2ffp_automation import VOLUME, decibels, value
from als2ffp_envelope import numeric


# Live serializes a send knob at its minimum as -70 dB, rather than zero.
SEND_OFF = 10 ** (-70 / 20) * (1 + 1e-7)


def bounded(number, limits):
    return min(limits[1], max(limits[0], number))


def send_gain(values):
    return decibels(sum(v for v in values if v > SEND_OFF))


def read(owner, path, default):
    return value(owner, f"{path}/Manual", value(owner, path, default))


def reverb_size(decay_ms):
    # Estimate a 60 dB tail using the native comb's typical 40 ms line. In
    # Fast Forward size changes both the feedback and the delay-line length.
    lo, hi = 0.0, 1.0
    for _ in range(16):
        size = (lo + hi) / 2
        tail = 40 * (0.7 + 0.8 * size) * -60 / decibels(0.65 + 0.2 * size)
        if tail < decay_ms:
            lo = size
        else:
            hi = size
    return (lo + hi) / 2


class MixEffects:
    def __init__(self, live, automation, report):
        self.automation = automation
        self.project = automation.project
        self.output = report["mix_effects"] = {"version": 1, "returns": [], "diagnostics": []}
        self.by_id = {s.id: s for s in automation.sources}
        tracks = {row["track_id"]: row["source_track_id"] for row in report["tracks"]}
        self.tracks = [(track, self.by_id[tracks[track["id"]]]) for track in self.project["tracks"]]
        self.pre = {p.get("Id"): p.get("Value") == "true" for p in live.findall("SendsPre/SendPreBool")}

    def diagnostic(self, source, category, detail, **fields):
        self.output["diagnostics"].append({"source_track_id": source.id, "category": category,
                                           "detail": detail, **fields})

    def members(self, source):
        """Walk actual output edges, not just visual group membership."""
        levels = [source]
        while (group_id := value(levels[-1].track, "TrackGroupId", "-1")) != "-1":
            output = value(levels[-1].track, "DeviceChain/AudioOutputRouting/Target", "AudioOut/GroupTrack")
            group = self.by_id.get(group_id)
            if output != "AudioOut/GroupTrack" or group is None or group.track.tag != "GroupTrack" or group in levels:
                break
            levels.append(group)
        return levels

    def control(self, destination, source, device, source_key, target, default, bounds, tolerance, notes=()):
        signal = source.control(device, source_key, read(device, source_key, default))
        base = bounded(signal.base, bounds)
        if base != signal.base:
            self.diagnostic(source, "approximation", "base value limited to the Fast Forward target range",
                            owner=destination["id"], target=target)
        self.automation.lane(destination, target, [signal], lambda v: v[0], bounds, tolerance, notes=notes)
        return base

    def return_effect(self, source, bus, device):
        if read(device, "On", "true") == "false" or device.tag not in ("Delay", "Reverb"):
            return
        kind = device.tag.lower()
        effect_id = f"{kind}{len(bus['effects']) + 1}"
        notes = ("native algorithm; Live decay, diffusion, filters and modulation are not reproduced",) if (
            kind == "reverb") else ("native delay uses one time; Live stereo offsets, filters, ping-pong and "
                                     "modulation are not reproduced",)
        self.diagnostic(source, "approximation", notes[0], device=source.device_info(device), owner=bus["id"])

        def parameter(source_key, key, default, bounds=(0, 1)):
            return self.control(bus, source, device, source_key, f"{effect_id}.{key}", default, bounds, 0.001, notes)

        if kind == "reverb":
            params = {"mix": parameter("MixDirect", "mix", "0.25"),
                      "size": reverb_size(numeric(read(device, "DecayTime", "1000")))}
        else:
            if read(device, "DelayLine_SyncL", "false") == "true":
                sixteenths = numeric(read(device, "DelayLine_SyncedSixteenthL", "1"))
                offset = numeric(read(device, "DelayLine_OffsetL", "0"))
                time = sixteenths * 15 / self.project["tempo"] * (1 + offset / 100)
                self.diagnostic(source, "approximation", "tempo-synced delay fixed at the imported project tempo",
                                device=source.device_info(device), owner=bus["id"])
            else:
                time = numeric(read(device, "DelayLine_TimeL", "0.3"))
            params = {"time": bounded(time, (0.01, 2)), "mix": parameter("DryWet", "mix", "0.25"),
                      "feedback": parameter("Feedback", "feedback", "0.35", (0, 0.95))}
        bus["effects"].append({"id": effect_id, "kind": kind, "params": params})

    def returns(self):
        destinations = {}
        for source in self.automation.sources:
            if source.track.tag != "ReturnTrack":
                continue
            slot = len(destinations)
            index = self.project["next_id"]["return"]
            self.project["next_id"]["return"] += 1
            ret = f"r{index}"
            volume = source.control(source.mixer, "Volume", "1")
            bus = {"id": ret, "name": value(source.track, "Name/EffectiveName", ret),
                   "volume_db": bounded(decibels(volume.base), VOLUME), "pan": 0,
                   "muted": read(source.mixer, "Speaker", "true") == "false", "effects": []}
            self.project["returns"].append(bus)
            destinations[str(slot)] = ret
            self.output["returns"].append({"source_track_id": source.id, "slot": slot, "return_id": ret})
            self.automation.lane(bus, "volume", [volume], lambda v: decibels(v[0]), VOLUME, 0.025)
            bus["pan"] = self.control(bus, source, source.mixer, "Pan", "pan", "0", (-1, 1), 0.001)
            for device in source.devices:
                self.return_effect(source, bus, device)
        return destinations

    def sends(self, destinations):
        by_source = {}
        for source in self.automation.sources:
            for holder in source.track.findall("DeviceChain/Mixer/Sends/TrackSendHolder"):
                slot = holder.get("Id")
                signal = source.control(holder, "Send", "0")
                if not (signal.base > SEND_OFF or any(signal.at(t) > SEND_OFF for t in (*signal.times, 0))):
                    continue
                if value(holder, "Active", "true") == "false":
                    reason = "send slot is disabled"
                elif slot not in destinations:
                    reason = "send slot has no matching return"
                elif source.track.tag in ("ReturnTrack", "MasterTrack"):
                    reason = "Fast Forward cannot send from a return or master"
                elif self.pre.get(slot):
                    reason = "pre-fader send cannot be represented by a Fast Forward post-fader send"
                else:
                    by_source.setdefault(source.id, {}).setdefault(destinations[slot], []).append(signal)
                    continue
                if signal.row is not None:
                    signal.row["reason"] = reason
                self.diagnostic(source, "unmapped_send", reason, slot=slot)
        for track, source in self.tracks:
            levels = self.members(source)
            for ret in destinations.values():
                contributions = [(level, signal) for level in levels
                                 for signal in by_source.get(level.id, {}).get(ret, ())]
                if not contributions:
                    continue
                signals = [signal for _, signal in contributions]
                notes = []
                if len(levels) > 1:
                    notes.append("flattened post-fader send: group sends are distributed to members; direct sends "
                                 "on members now include flattened group gain and effects")
                if any(signal.envelope is not None for signal in signals):
                    notes.append("send off in an envelope is limited to the Fast Forward -60 dB floor")
                level_db = bounded(send_gain([s.base for s in signals]), VOLUME)
                if any(s.base > SEND_OFF for s in signals):
                    track["sends"].append({"return": ret, "level_db": level_db})
                target = f"send.{ret}"
                if notes:
                    self.diagnostic(source, "approximation", "; ".join(notes), owner=track["id"], target=target,
                                    contributors=[level.id for level, _ in contributions])
                self.automation.lane(track, target, signals, send_gain, VOLUME, 0.025, notes=notes)

    def apply(self):
        self.sends(self.returns())
