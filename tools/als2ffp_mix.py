"""Translate the Live mixer features that have editable native destinations."""

from als2ffp_automation import FADER_GATE_NOTE, VOLUME, decibels, value
from als2ffp_envelope import numeric


# Live serializes a send knob at its minimum as -70 dB, rather than zero.
SEND_OFF = 10 ** (-70 / 20) * (1 + 1e-7)
FREQUENCY = (20, 20000)
FLAT_BAND = {"kind": "peak", "frequency_hz": 1000, "gain_db": 0, "q": 1}
EQ_SHAPES = {"0": ("high_pass", 48), "1": ("high_pass", 12), "2": ("low_shelf", None),
             "3": ("peak", None), "5": ("high_shelf", None), "6": ("low_pass", 12),
             "7": ("low_pass", 48)}
FILTER_SHAPES = {"0": "low_pass", "1": "high_pass"}
UTILITY_DEFAULTS = {"PhaseInvertL": 0, "PhaseInvertR": 0, "ChannelMode": 1, "StereoWidth": 1,
                    "MidSideBalanceOn": 0, "Mono": 0, "BassMono": 0, "BassMonoAudition": 0,
                    "Balance": 0, "DcFilter": 0}


def bounded(number, limits):
    return min(limits[1], max(limits[0], number))


def send_gain(values):
    return decibels(sum(v for v in values if v > SEND_OFF))


def read(owner, path, default):
    return value(owner, f"{path}/Manual", value(owner, path, default))


def rack_devices(node):
    """Find the first device list on each branch without visiting a child rack twice."""
    if node.tag == "Devices":
        yield from node
    else:
        for child in node:
            yield from rack_devices(child)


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
        tracks = {row["track_id"]: row["source_track_id"] for row in report["tracks"]}
        self.tracks = [(track, automation.by_id[tracks[track["id"]]]) for track in self.project["tracks"]]
        self.pre = {p.get("Id"): p.get("Value") == "true" for p in live.findall("SendsPre/SendPreBool")}
        self.enabled_devices = {}

    def diagnostic(self, source, category, detail, **fields):
        self.output["diagnostics"].append({"source_track_id": source.id, "category": category,
                                           "detail": detail, **fields})

    def enabled(self, source, device):
        if device in self.enabled_devices:
            return self.enabled_devices[device]
        switch = source.control(device, "On", read(device, "On", "true"), step=True)
        enabled = bool(switch.at(0))
        self.enabled_devices[device] = enabled
        if switch.row is not None:
            state = "on" if enabled else "off"
            if any(bool(switch.at(t)) != enabled for t in switch.times if t > 0):
                reason = f"native device bypass cannot be automated; fixed at its beat 0 state ({state})"
                self.diagnostic(source, "approximation", reason, device=source.device_info(device))
            else:
                reason = f"arrangement keeps device {state} throughout playback"
            switch.row["reason"] = reason
        return enabled

    def eq_gains(self, destination, source):
        """Supply dB offsets to the existing mixer lane before its single clamp."""
        gains = []
        notes = ("EQ Eight output gain folded into the destination fader; its original position in the "
                 "device chain and group send taps is not reproduced",)
        for level in self.automation.ancestry(source):
            for device in level.devices:
                if device.tag != "Eq8" or not self.enabled(level, device):
                    continue
                signal = level.control(device, "GlobalGain", read(device, "GlobalGain", "0"))
                if signal.base or signal.envelope is not None:
                    gains.append(signal)
                    self.diagnostic(level, "approximation", notes[0], device=level.device_info(device),
                                    owner=destination.get("id", "master"), target="volume", base_db=signal.base)
        return gains, notes if gains else ()

    @staticmethod
    def explain(source, node, reason):
        if node is None:
            return
        for parameter in node.iter():
            for row, _ in source.by_parameter.get(parameter, ()):
                if row["reason"] == "no configured translation":
                    row["reason"] = reason

    def control(self, destination, source, device, source_key, target, default, bounds, tolerance, notes=(),
                convert=float, exponential=False):
        signal = source.control(device, source_key, read(device, source_key, default))
        raw = convert(signal.base)
        base = bounded(raw, bounds)
        if base != raw:
            self.diagnostic(source, "approximation", "base value limited to the Fast Forward target range",
                            owner=destination["id"], target=target)
        self.automation.lane(destination, target, [signal], lambda v: convert(v[0]), bounds, tolerance,
                             exponential, notes)
        return base

    def eq_band(self, track, source, band, target, scale, notes):
        if band is None:
            return FLAT_BAND.copy()
        if read(band, "IsOn", "false") == "false":
            self.explain(source, band, "EQ Eight band is disabled")
            return FLAT_BAND.copy()
        mode = read(band, "Mode", "3")
        if mode not in EQ_SHAPES:
            reason = "EQ Eight notch has no native track EQ shape" if mode == "4" else "unknown EQ Eight band shape"
            self.explain(source, band, reason)
            self.diagnostic(source, "unsupported_fx", reason, owner=track["id"], target=target)
            return FLAT_BAND.copy()
        kind, slope = EQ_SHAPES[mode]
        mapped = {"kind": kind, "gain_db": 0, "frequency_hz": self.control(
            track, source, band, "Freq", f"{target}.frequency", "1000", FREQUENCY, 0.002, notes, exponential=True)}
        for key in ("Mode", "IsOn"):
            self.explain(source, band.find(key), "native EQ band enable and shape are not automatable")
        if slope:
            mapped["slope_db"] = slope
            self.explain(source, band.find("Gain"), "native pass filters have no gain control")
        else:
            mapped["gain_db"] = self.control(track, source, band, "Gain", f"{target}.gain", "0", (-24, 24),
                                             0.025, notes, convert=lambda gain: gain * scale)
        if kind == "peak":
            mapped["q"] = self.control(track, source, band, "Q", f"{target}.q", "1", (0.1, 12), 0.005, notes)
        else:
            self.explain(source, band.find("Q"), "native EQ Q is available only on peak bands")
        return mapped

    def track_effect(self, track, source, device, inherited):
        if device.tag not in ("Eq8", "AutoFilter") or not self.enabled(source, device):
            return
        if device.tag == "Eq8" and read(device, "Mode", "0") != "0":
            reason = "native EQ cannot reproduce the EQ Eight L/R or M/S modes"
        elif device.tag == "AutoFilter" and read(device, "FilterType", "0") not in FILTER_SHAPES:
            reason = "Live Auto Filter shape has no native track EQ equivalent"
        else:
            reason = None
        if reason:
            self.explain(source, device, reason)
            self.diagnostic(source, "unsupported_fx", reason, device=source.device_info(device), owner=track["id"])
            return
        insert = self.project["next_id"].get("insert", 1)
        insert_id = f"i{insert}"
        notes = []
        if inherited:
            notes.append("group effect copied to routed members in chain order, before their flattened faders")
        if device.tag == "Eq8":
            notes.append("native EQ response; Live adaptive Q and non-peak Q are not reproduced")
            scale = numeric(read(device, "Scale", "1"))
            bands = [self.eq_band(track, source, device.find(f"Bands.{i}/ParameterA"), f"{insert_id}.band{i + 1}",
                                  scale, notes) for i in range(8)]
            self.explain(source, device.find("Scale"), "EQ Eight scale is baked into native band gains at its manual value")
        else:
            notes.append("native pass band; Live resonance, circuit drive, envelope and LFO are not reproduced")
            kind = FILTER_SHAPES[read(device, "FilterType", "0")]
            slope = 24 if read(device, "Slope", "true") == "true" else 12
            # Live saves the cutoff as a fractional MIDI note, not as Hz.
            cutoff = self.control(track, source, device, "Cutoff", f"{insert_id}.band1.frequency", "135",
                                  FREQUENCY, 0.002, notes, convert=lambda pitch: 440 * 2 ** ((pitch - 69) / 12),
                                  exponential=True)
            bands = [{"kind": kind, "frequency_hz": cutoff, "slope_db": slope, "gain_db": 0},
                     *(FLAT_BAND.copy() for _ in range(7))]
        self.project["next_id"]["insert"] = insert + 1
        track.setdefault("inserts", []).append({"id": insert_id, "kind": "eq", "bypassed": False, "bands": bands})
        self.diagnostic(source, "approximation", "; ".join(notes), device=source.device_info(device),
                        owner=track["id"], insert_id=insert_id)

    def return_effect(self, source, bus, device):
        if device.tag not in ("Delay", "Reverb") or not self.enabled(source, device):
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
            bus = {"id": ret, "name": value(source.track, "Name/EffectiveName", ret), "pan": 0,
                   "muted": False, "effects": []}
            eq_gains, notes = self.eq_gains(bus, source)
            switches = self.automation.speaker_switches(bus, [source])
            first_switch = 1 + len(eq_gains)
            if switches:
                notes += (FADER_GATE_NOTE,)

            def gain_db(values):
                if not all(values[first_switch:]):
                    return decibels(0)
                return decibels(values[0]) + sum(values[1:first_switch])

            signals = [volume, *eq_gains, *switches]
            bus["volume_db"] = bounded(gain_db([signal.base for signal in signals]), VOLUME)
            self.project["returns"].append(bus)
            destinations[str(slot)] = ret
            self.output["returns"].append({"source_track_id": source.id, "slot": slot, "return_id": ret})
            self.automation.lane(bus, "volume", signals, gain_db, VOLUME, 0.025, notes=notes)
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
            levels = self.automation.ancestry(source)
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

    def utility_limits(self, source, device):
        on = source.control(device, "On", read(device, "On", "true"), step=True)
        controls = []
        for name, neutral in UTILITY_DEFAULTS.items():
            signal = source.control(device, name, read(device, name, neutral))
            times = {time for time in (*on.times, *signal.times) if time > 0}
            # Check each side of a knot so controls that start when Utility turns off are not reported as active.
            if (on.at(0) and signal.at(0) != neutral) or any(
                    on.at(t, before) and signal.at(t, before) != neutral for t in times for before in (True, False)):
                controls.append(name)
                self.explain(source, device.find(name), f"Utility {name} is not translated")
        if controls:
            self.diagnostic(source, "unsupported_fx", "Utility processing not translated: " + ", ".join(controls),
                            device=source.device_info(device), controls=controls)

    def report_device(self, source, device, in_rack=False):
        kind = device.tag
        if (kind == "StereoGain" and not in_rack and source.track.tag != "ReturnTrack"
                and value(device, "LegacyMode") != "true"):
            # Supported Utility gain, mute and bypass belong to the parent mixer conversion.
            self.utility_limits(source, device)
            return
        if not self.enabled(source, device):
            reason = "device is bypassed at the imported playback state"
            self.explain(source, device, reason)
            self.diagnostic(source, "bypassed_fx", reason, device=source.device_info(device))
            return
        if (branches := device.find("Branches")) is not None:
            for control in device:
                if control.tag.startswith("MacroControls."):
                    self.explain(source, control, "rack macro routing and parameter ranges are not translated")
            detail = "rack chains, chain mixer and macro routing are not translated"
            self.diagnostic(source, "unsupported_fx", detail, device=source.device_info(device), chains=len(branches))
            for nested in rack_devices(branches):
                self.report_device(source, nested, in_rack=True)
            self.explain(source, device, detail)
            return
        strip_kind = source.track.tag
        bus = strip_kind in ("MasterTrack", "ReturnTrack")
        if kind.endswith("PluginDevice"):
            reason = "plugin parameter has no automatic native mapping; plugin device was not translated"
        elif kind in ("Eq8", "AutoFilter") and bus:
            reason = "multiband and pass filters are not available on the Fast Forward master or return bus"
        elif in_rack:
            reason = "device is inside a rack whose chain routing is not translated"
        elif kind == "StereoGain" and value(device, "LegacyMode") == "true":
            reason = "Utility in legacy mode is not translated"
        elif kind in ("Eq8", "AutoFilter"):
            self.explain(source, device, "this EQ or filter control has no native translation")
            return
        elif kind in ("Delay", "Reverb") and strip_kind == "ReturnTrack":
            self.explain(source, device, "this control is not represented in the native return effect")
            return
        elif kind in ("Delay", "Reverb") and not bus:
            reason = "Fast Forward has no native delay or reverb insert for this track chain"
        elif strip_kind == "GroupTrack" and kind in ("Compressor2", "GlueCompressor"):
            reason = "group compression cannot be distributed to members: it acts on their summed signal"
        else:
            reason = "device has no configured native translation on this strip"
        self.explain(source, device, reason)
        self.diagnostic(source, "unsupported_fx", reason, device=source.device_info(device))

    def report_routing(self, source):
        strip = source.track
        output = value(strip, "DeviceChain/AudioOutputRouting/Target")
        standard = output in (None, "AudioOut/Master") or (output == "AudioOut/GroupTrack" and
                    len(self.automation.ancestry(source)) > 1) or (
                        strip.tag == "MasterTrack" and output == "AudioOut/External/S0")
        if not standard:
            self.diagnostic(source, "unsupported_routing", "custom audio output routing is not translated", target=output)
        elif output == "AudioOut/Master" and value(strip, "TrackGroupId", "-1") != "-1":
            self.diagnostic(source, "unsupported_routing", "track routes past its visual parent group; group effects "
                            "and sends are not copied to this output", target=output)
        if strip.tag == "GroupTrack":
            pan = source.control(source.mixer, "Pan", "0")
            if pan.base or pan.envelope is not None:
                reason = "flattened groups have no group pan control"
                self.explain(source, source.mixer.find("Pan"), reason)
                self.diagnostic(source, "unsupported_routing", reason)
            if value(source.mixer, "SoloSink") == "true":
                self.diagnostic(source, "unsupported_routing", "flattened groups have no group solo control")

    def apply(self):
        self.sends(self.returns())
        for track, source in self.tracks:
            for level in self.automation.ancestry(source):
                for device in level.devices:
                    self.track_effect(track, level, device, inherited=level is not source)
        for source in self.automation.sources:
            self.report_routing(source)
            for device in source.devices:
                self.report_device(source, device)
