"""Exercise the Live mixer translation through the converter and Fast Forward."""

import json
import math
import unittest
import wave
from xml.etree import ElementTree as ET

import test_als2ffp as fixture
from als2ffp_automation import Automation
from test_als2ffp import FF, midi_clip, track
from test_als2ffp_automation import control, devices, envelope, envelopes, event


def send(slot, manual, target, active="true"):
    return (f'<TrackSendHolder Id="{slot}"><Active Value="{active}"/>'
            f'{control("Send", manual, target)}</TrackSendHolder>')


def mixer(*sends):
    return f'<Volume><Manual Value="0.5"/></Volume><Sends>{"".join(sends)}</Sends>'


class Mix(unittest.TestCase):
    setUp = fixture.Conversion.setUp
    convert = fixture.Conversion.convert
    load = fixture.Conversion.load
    check_ff = fixture.Conversion.check_ff

    def report(self):
        return json.loads((self.output / "example.manifest.json").read_text())

    def test_postfader_group_send_roundtrips_with_native_returns(self):
        ride = envelope(40, event(-63072000, 0), event(0, 0.125), event(2, 1))
        group = track("Group", 7, "", mixer(send(0, 0.25, 46), send(1, 0.125, 40))
                      + '<Pan><Manual Value="0.1"/></Pan><SoloSink Value="true"/>', envelopes=envelopes(ride))
        note = ('<Notes><KeyTracks><KeyTrack><MidiKey Value="60"/><Notes>'
                '<MidiNoteEvent Time="0" Duration="2" Velocity="100"/>'
                '</Notes></KeyTrack></KeyTracks></Notes>')
        member = track("Midi", 8, midi_clip(0, 3, note), mixer(send(0, 0.0003162277571, 47), send(1, 0.125, 41)),
                       group="7", chain=devices('<Eq8 Id="3"><Bands.0><ParameterA><IsOn Value="true"/>'
                                                '<Mode Value="3"/></ParameterA></Bands.0></Eq8>'))
        reverb = track("Return", 9, "", chain=devices(
            f'<Reverb Id="1">{control("MixDirect", 1, 42)}{control("DecayTime", 1000, 43)}</Reverb>'))
        delay = track("Return", 10, "", chain=devices(
            f'<Delay Id="2">{control("DryWet", 1, 44)}{control("Feedback", 0.5, 45)}'
            '<DelayLine_SyncL><Manual Value="true"/></DelayLine_SyncL>'
            '<DelayLine_SyncR><Manual Value="true"/></DelayLine_SyncR>'
            '<DelayLine_SyncedSixteenthL><Manual Value="2"/></DelayLine_SyncedSixteenthL>'
            '<DelayLine_SyncedSixteenthR><Manual Value="2"/></DelayLine_SyncedSixteenthR></Delay>'))
        pre = '<SendsPre><SendPreBool Id="0" Value="true"/></SendsPre>'
        data = self.load(self.convert(group + member + reverb + delay, live_settings=pre))
        self.assertEqual([r["id"] for r in data["returns"]], ["r1", "r2"])
        self.assertEqual(data["next_id"]["return"], 3)
        self.assertEqual(data["returns"][0]["effects"][0]["kind"], "reverb")
        effect, = data["returns"][1]["effects"]
        self.assertEqual(effect["kind"], "delay")
        self.assertEqual(effect["params"]["time"], 0.25)
        strip, = data["tracks"]
        self.assertEqual(strip["sends"], [{"return": "r2", "level_db": 20 * math.log10(0.25)}])
        lane = next(lane for lane in strip["automation"] if lane["target"] == "send.r2")
        self.assertAlmostEqual(lane["points"][-1]["value"], 20 * math.log10(1.125))
        report = self.report()
        mapped = next(row for row in report["automation"]["envelopes"] if row["automation_target_id"] == "40")
        self.assertEqual(mapped["destinations"], [{"owner": "t1", "target": "send.r2"}])
        issues = report["issues"]
        self.assertFalse([row for row in issues if row["source_track_id"] in ("9", "10")], issues)
        self.assertFalse([row for row in issues if row["detail"] == "nonzero sends"
                          or row["detail"].startswith("Live device processing not reproduced")], issues)
        self.assertTrue(any("unassigned instrument" in row["detail"] for row in issues))
        diagnostics = report["mix_effects"]["diagnostics"]
        unmapped_sends = [row for row in diagnostics if row["category"] == "unmapped_send"]
        dropped, = unmapped_sends
        self.assertEqual(dropped["source_track_id"], "7")
        self.assertIn("pre-fader send", dropped["detail"])
        for control_name in ("group pan", "group solo"):
            self.assertTrue(any(control_name in row["detail"] for row in issues + diagnostics))
        self.assertTrue(any(row["category"] == "approximation" and row.get("target") == "send.r2"
                            for row in diagnostics))
        if FF:
            # Disk edits round-trip the project and give the otherwise unassigned note track a sound.
            self.check_ff("track", "patch", "t1", "init")
            self.check_ff("track", "mute", "t1", "off")
            self.check_ff("state")
            lane = next(row for row in self.check_ff("automation", "list", "t1", "--at", "1")
                        ["tracks"][0]["lanes"] if row["target"] == "send.r2")
            self.assertAlmostEqual(lane["value"], 20 * math.log10(0.6875), delta=0.05)
            rendered = self.output / "render.wav"
            self.check_ff("render", str(rendered), "--to", "3", "--tail", "0.25", "--bits", "16")
            with wave.open(str(rendered)) as wav:
                self.assertTrue(any(wav.readframes(wav.getnframes())))
            measured = self.check_ff("measure", "--return", "r2", "--to", "3")
            self.assertIsNotNone(measured["peak_dbfs"])

    def test_return_speaker_uses_playback_state_and_fader_for_later_switches(self):
        note = ('<Notes><KeyTracks><KeyTrack><MidiKey Value="60"/><Notes>'
                '<MidiNoteEvent Time="0" Duration="3" Velocity="100"/>'
                '</Notes></KeyTrack></KeyTracks></Notes>')
        source = track("Midi", 8, midi_clip(0, 3, note), mixer(send(0, 0.25, 40), send(1, 0.25, 41)))
        constant = track("Return", 9, "", control("Speaker", "false", 42),
                         envelopes=envelopes(envelope(42, event(0, "true", "Bool"))))
        switching = track("Return", 10, "", control("Speaker", "false", 43), envelopes=envelopes(
            envelope(43, event(0, "true", "Bool"), event(2, "false", "Bool"))))
        first, second = self.load(self.convert(source + constant + switching))["returns"]
        if FF:
            self.check_ff("track", "patch", "t1", "init")
            for bus in ("r1", "r2"):
                measured = self.check_ff("measure", "--return", bus, "--to", "1", "--tail", "0")
                self.assertIsNotNone(measured["peak_dbfs"], f"Speaker automation silenced {bus} at beat zero")
        self.assertFalse(first["muted"])
        self.assertFalse(second["muted"])
        lane, = second["automation"]
        self.assertEqual(lane["target"], "volume")
        self.assertEqual(lane["points"][0], {"beat": 0, "value": 0})
        self.assertEqual(lane["points"][-1], {"beat": 2, "value": -60})
        rows = {row["automation_target_id"]: row["destinations"] for row in self.report()["automation"]["envelopes"]}
        self.assertEqual(rows["42"], [{"owner": "r1", "target": "muted"}])
        self.assertEqual(rows["43"], [{"owner": "r2", "target": "volume"}])

    def test_track_eq_and_nested_group_filter_keep_order_and_motion(self):
        def eq_band(index, mode, frequency, q, target, on="true"):
            return (f'<Bands.{index}><ParameterA><IsOn Value="{on}"/><Mode Value="{mode}"/>'
                    f'{control("Freq", frequency, target)}{control("Q", q, target + 1)}'
                    f'{control("Gain", -3, target + 2)}</ParameterA></Bands.{index}>')

        eq = ('<Eq8 Id="2">' + eq_band(0, 3, 200, 1, 50) + eq_band(1, 0, 30, 0.7, 60)
              + eq_band(7, 5, 6000, 1, 70, on="false") + '</Eq8>')
        bypass = '<Eq8 Id="3"><On><Manual Value="false"/></On>' + eq_band(0, 7, 400, 1, 90) + '</Eq8>'
        filter_ = ('<AutoFilter Id="4"><FilterType Value="0"/><Slope Value="true"/>'
                   + control("Cutoff", 69, 80) + '</AutoFilter>')
        outer = track("Group", 5, "", chain=devices(filter_), envelopes=envelopes(
            envelope(80, event(0, 69), event(2, 81))))
        inner = track("Group", 6, "", chain=devices('<Eq8 Id="5">' + eq_band(0, 7, 1800, 1, 100) + '</Eq8>'),
                      group="5")
        child = track("Midi", 7, "", chain=devices(bypass, eq), group="6", envelopes=envelopes(
            envelope(50, event(0, 200), event(2, 800)), envelope(51, event(0, 1), event(2, 2)),
            envelope(70, event(0, 1000), event(2, 4000)), envelope(90, event(0, 400), event(2, 10))))
        data = self.load(self.convert(outer + inner + child))
        strip, = data["tracks"]
        self.assertEqual([e["id"] for e in strip["inserts"]], ["i1", "i2", "i3"])
        self.assertEqual(data["next_id"]["insert"], 4)
        local, inner_eq, group_filter = [e["bands"] for e in strip["inserts"]]
        self.assertEqual([b["kind"] for b in local[:2]], ["peak", "high_pass"])
        self.assertEqual(local[1]["slope_db"], 48)
        self.assertEqual(local[7]["gain_db"], 0)
        self.assertEqual(inner_eq[0]["kind"], "low_pass")
        self.assertEqual(group_filter[0]["slope_db"], 24)
        self.assertEqual(group_filter[0]["frequency_hz"], 440)
        lanes = {lane["target"]: lane for lane in strip["automation"]}
        self.assertEqual(set(lanes), {"i1.band1.frequency", "i1.band1.q", "i3.band1.frequency"})
        self.assertEqual(lanes["i3.band1.frequency"]["points"][-1]["value"], 880)
        rows = {row["automation_target_id"]: row for row in self.report()["automation"]["envelopes"]}
        self.assertIn("band is disabled", rows["70"]["reason"])
        self.assertIn("device is bypassed", rows["90"]["reason"])
        if FF:
            cli = self.check_ff("automation", "list", "t1", "--at", "1")
            values = {lane["target"]: lane["value"] for lane in cli["tracks"][0]["lanes"]}
            self.assertAlmostEqual(values["i1.band1.frequency"], 500, delta=1)
            self.assertAlmostEqual(values["i1.band1.q"], 1.5)
            self.assertAlmostEqual(values["i3.band1.frequency"], 440 * math.sqrt(2), delta=1)

    def test_eq_output_gain_combines_with_the_existing_fader_lane(self):
        group = track("Group", 5, "", chain=devices(f'<Eq8 Id="9">{control("GlobalGain", 0, 80)}</Eq8>'),
                      envelopes=envelopes(envelope(80, event(0, 0), event(2, -3))))
        child = track("Midi", 6, "", group="5", mixer=control("Volume", 0.5, 70),
                      chain=devices(f'<Eq8 Id="1">{control("GlobalGain", -5.8125, 60)}</Eq8>',
                                    f'<Eq8 Id="2"><On Value="false"/>{control("GlobalGain", -12, 61)}</Eq8>'),
                      envelopes=envelopes(envelope(70, event(0, 0.5), event(2, 1))))
        strip, = self.load(self.convert(group + child))["tracks"]
        self.assertAlmostEqual(strip["volume_db"], 20 * math.log10(0.5) - 5.8125)
        lane, = [lane for lane in strip["automation"] if lane["target"] == "volume"]
        self.assertAlmostEqual(lane["points"][0]["value"], strip["volume_db"])
        self.assertAlmostEqual(lane["points"][-1]["value"], -5.8125 - 3)
        row = next(row for row in self.report()["automation"]["envelopes"] if row["automation_target_id"] == "80")
        self.assertEqual(row["destinations"], [{"owner": "t1", "target": "volume"}])
        if FF:
            cli = self.check_ff("automation", "list", "t1", "--at", "1")
            lane, = cli["tracks"][0]["lanes"]
            self.assertAlmostEqual(lane["value"], 20 * math.log10(0.75) - 5.8125 - 1.5, delta=0.05)

    def test_shared_group_ancestry_stops_at_the_actual_audio_output(self):
        def route(target):
            return f'<AudioOutputRouting><Target Value="{target}"/></AudioOutputRouting>'

        group = track("Group", 5, "")
        inner = track("Group", 6, "", group="5", chain=route("AudioOut/Master"))
        routed = track("Audio", 7, "", group="6", chain=route("AudioOut/GroupTrack"))
        direct = track("Audio", 8, "", group="5", chain=route("AudioOut/Master"))
        sources = ET.fromstring(f"<LiveSet><Tracks>{group}{inner}{routed}{direct}</Tracks></LiveSet>")
        converter = Automation(sources, {"tracks": []}, {"tracks": [], "issues": []}, None, 960)
        routes = {source.id: [strip.id for strip in converter.ancestry(source)] for source in converter.sources}
        self.assertEqual(routes, {"5": ["5"], "6": ["6"], "7": ["7", "6"], "8": ["8"]})

    def test_device_bypass_uses_playback_state_for_bands_and_output_gain(self):
        def eq(device, target, on, gain):
            return (f'<Eq8 Id="{device}">{control("On", on, target)}{control("GlobalGain", gain, target + 1)}'
                    '<Bands.0><ParameterA><IsOn Value="true"/><Mode Value="3"/>'
                    '<Freq Value="250"/></ParameterA></Bands.0></Eq8>')

        strip = track("Midi", 7, "", chain=devices(eq(1, 60, "true", -12), eq(2, 70, "false", -3),
                                                   eq(3, 80, "false", -2)), envelopes=envelopes(
            envelope(60, event(-63072000, "false", "Bool"), event(4, "false", "Bool")),
            envelope(70, event(-1, "true", "Bool")),
            envelope(80, event(0, "true", "Bool"), event(2, "false", "Bool"))))
        imported, = self.load(self.convert(strip))["tracks"]
        self.assertAlmostEqual(imported["volume_db"], -5)
        self.assertEqual(len(imported["inserts"]), 2)
        report = self.report()
        decisions = {row["automation_target_id"]: row["reason"] for row in report["automation"]["envelopes"]}
        self.assertIn("off throughout playback", decisions["60"])
        self.assertIn("on throughout playback", decisions["70"])
        self.assertIn("beat 0", decisions["80"])
        self.assertTrue(any(row["category"] == "approximation" and "beat 0" in row["detail"]
                            for row in report["mix_effects"]["diagnostics"]))

    def test_diagnoses_active_utility_controls_without_changing_gain(self):
        stereo = (control("Mono", "true", 76) + control("PhaseInvertL", "true", 77)
                  + control("BassMono", "false", 78) + control("StereoWidth", 0.75, 79))
        group = track("Group", 5, "", chain=devices(
            f'<StereoGain Id="1">{control("Gain", 0.5, 70)}{stereo}</StereoGain>'),
            envelopes=envelopes(envelope(78, event(1, "true", "Bool"))))
        bypassed = f'<StereoGain Id="2">{control("On", "false", 72)}{control("Mono", "true", 80)}</StereoGain>'
        neutral = f'<StereoGain Id="3">{control("Gain", 0.5, 81)}{control("StereoWidth", 1, 82)}</StereoGain>'
        inactive = (f'<StereoGain Id="4">{control("On", "true", 83)}{control("PhaseInvertR", "false", 84)}'
                    '</StereoGain>')
        child = track("Midi", 6, "", chain=devices(bypassed, neutral, inactive), group="5",
                      envelopes=envelopes(envelope(83, event(1, "false", "Bool")),
                                          envelope(84, event(1, "true", "Bool"))))
        strip, = self.load(self.convert(group + child))["tracks"]
        self.assertAlmostEqual(strip["volume_db"], 20 * math.log10(0.25))
        report = self.report()
        diagnostics = [r for r in report["mix_effects"]["diagnostics"] if r["category"] == "unsupported_fx"]
        diagnostic, = diagnostics
        self.assertEqual(diagnostic["device"]["id"], "1")
        self.assertEqual(set(diagnostic["controls"]), {"Mono", "PhaseInvertL", "BassMono", "StereoWidth"})
        row = next(r for r in report["automation"]["envelopes"] if r["automation_target_id"] == "78")
        self.assertIn("Utility BassMono", row["reason"])
        self.assertFalse(row["destinations"])

    def test_sidecar_distinguishes_rack_macros_plugins_and_unmapped_routing(self):
        plugin = ('<PluginDevice Id="6"><PluginDesc><Vst3PluginInfo><Name Value="Fixture FX"/>'
                  '</Vst3PluginInfo></PluginDesc><ParameterList><PluginFloatParameter>'
                  '<ParameterName Value="Drive"/><ParameterId Value="17"/>'
                  f'{control("ParameterValue", 0.25, 91)}</PluginFloatParameter></ParameterList></PluginDevice>')
        rack = ('<AudioEffectGroupDevice Id="5">' + control("MacroControls.0", 20, 90)
                + '<Branches><AudioEffectBranch><DeviceChain><AudioToAudioDeviceChain><Devices>'
                + plugin + '</Devices></AudioToAudioDeviceChain></DeviceChain></AudioEffectBranch></Branches>'
                '</AudioEffectGroupDevice>')
        route = '<AudioOutputRouting><Target Value="AudioOut/Track.7"/></AudioOutputRouting>'
        source = track("Midi", 8, "", chain=route + devices(rack), envelopes=envelopes(
            envelope(90, event(0, 20), event(2, 50)), envelope(91, event(0, 0.25), event(2, 0.5))))
        strip, = self.load(self.convert(source))["tracks"]
        self.assertFalse(strip.get("inserts"))
        self.assertFalse(strip["automation"])
        report = self.report()
        macro, param = report["automation"]["envelopes"]
        self.assertIn("rack macro", macro["reason"])
        self.assertIn("plugin parameter", param["reason"])
        self.assertEqual(param["device"], {"type": "PluginDevice", "id": "6", "name": "Fixture FX"})
        self.assertEqual(param["parameter_name"], "Drive")
        self.assertEqual(param["parameter_id"], "17")
        self.assertTrue(any(row["category"] == "unsupported_routing" and row["target"] == "AudioOut/Track.7"
                            for row in report["mix_effects"]["diagnostics"]))


if __name__ == "__main__":
    unittest.main()
