"""End-to-end tests for editable Arrangement automation and its manifest."""

import json
import math
import unittest
from decimal import Decimal

import test_als2ffp as fixture
from als2ffp_envelope import sample
from test_als2ffp import FF, track


def envelope(target, *events):
    return f'''<AutomationEnvelope Id="{target}"><EnvelopeTarget>
      <PointeeId Value="{target}"/></EnvelopeTarget><Automation><Events>
      {''.join(events)}</Events></Automation></AutomationEnvelope>'''


def envelopes(*items):
    return f'<AutomationEnvelopes><Envelopes>{"".join(items)}</Envelopes></AutomationEnvelopes>'


def event(time, value, kind="Float", **controls):
    attrs = " ".join(f'{key}="{val}"' for key, val in controls.items())
    return f'<{kind}Event Time="{time}" Value="{value}" {attrs}/>'


def control(name, manual, target):
    return f'<{name}><Manual Value="{manual}"/><AutomationTarget Id="{target}"/></{name}>'


def devices(*items):
    return f'<DeviceChain><Devices>{"".join(items)}</Devices></DeviceChain>'


class Automation(unittest.TestCase):
    setUp = fixture.Conversion.setUp
    convert = fixture.Conversion.convert
    load = fixture.Conversion.load
    check_ff = fixture.Conversion.check_ff

    def test_preroll_ramp_and_same_beat_jump_keep_both_sides(self):
        volume = envelope(20, event(-63072000, 0.25), event(-2, 0.25),
                          event(2, 0.75), event(2, 0.125), event(4, 0.5))
        data = self.load(self.convert(track("Midi", 7, "", envelopes=envelopes(volume))))
        lane, = data["tracks"][0]["automation"]
        self.assertEqual(lane["target"], "volume")
        points = {round(p["beat"] * 960): p["value"] for p in lane["points"]}
        self.assertEqual(len(points), len(lane["points"]))
        self.assertAlmostEqual(points[0], 20 * math.log10(0.5))
        self.assertAlmostEqual(points[1919], 20 * math.log10(0.75 - 0.125 / 960))
        self.assertAlmostEqual(points[1920], 20 * math.log10(0.125))
        report = self.manifest()
        self.assertEqual(report["counts"]["mapped_events"], 5)
        self.assertEqual(report["lanes"][0]["source_duplicate_events"], 1)
        if FF:
            for beat, amplitude in [(0, 0.5), (1, 0.625), (1919 / 960, 0.75 - 0.125 / 960),
                                    (2, 0.125), (3, 0.3125), (8, 0.5)]:
                row, = self.check_ff("automation", "list", "t1", "--at", str(beat))["tracks"][0]["lanes"]
                self.assertAlmostEqual(row["value"], 20 * math.log10(amplitude), delta=0.05)

    def test_speaker_and_active_utility_compose_with_track_and_group_faders(self):
        group = f'''<GroupTrack Id="2"><DeviceChain><Mixer>
          {control("Volume", 0.5, 51)}</Mixer></DeviceChain></GroupTrack>'''
        utility = f'''<StereoGain Id="0">{control("Gain", 0.5, 21)}
          {control("On", "true", 22)}</StereoGain>'''
        automation = envelopes(
            envelope(20, event(0, 0.5), event(4, 1)),
            envelope(21, event(0, 0.5), event(4, 0.25)),
            envelope(22, event(0, "true", "Bool"), event(3, "false", "Bool")),
            envelope(23, event(0, "true", "Bool"), event(2, "false", "Bool"),
                     event(2.5, "true", "Bool")),
        )
        # Put Speaker first so the fixture's default Speaker does not override it.
        mixer = control("Speaker", "false", 23) + control("Volume", 0.5, 20)
        data = self.load(self.convert(group + track("Audio", 7, "", mixer, devices(utility), "2", automation)))
        leaf, = data["tracks"]
        self.assertFalse(leaf["muted"])
        lane, = leaf["automation"]
        points = {round(p["beat"] * 960): p["value"] for p in lane["points"]}
        self.assertEqual(points[1920], -60)
        self.assertEqual(points[2399], -60)
        self.assertAlmostEqual(points[2880], 20 * math.log10(0.875 * 0.5))
        self.assertGreater(points[1919], -20)
        if FF:
            for beat, amplitude in [(0, 0.125), (1, 0.625 * 0.4375 * 0.5), (2.25, 0.001),
                                    (2.5, 0.8125 * 0.34375 * 0.5), (3.5, 0.9375 * 0.5)]:
                row, = self.check_ff("automation", "list", "t1", "--at", str(beat))["tracks"][0]["lanes"]
                self.assertAlmostEqual(row["value"], 20 * math.log10(amplitude), delta=0.05)
        report = self.manifest()
        self.assertEqual(report["counts"]["mapped_envelopes"], 4)
        self.assertTrue(any("not silence" in note for note in report["lanes"][0]["approximations"]))

    @unittest.skipUnless(FF, "FAST_FORWARD required to validate native targets")
    def test_configured_curved_cutoff_decay_and_sustain_read_back_in_native_units(self):
        def parameter(name, target):
            return f'''<PluginFloatParameter Id="{target}"><ParameterName Value="{name}"/>
              <ParameterId Value="{target + 100}"/>{control("ParameterValue", 0, target)}
              </PluginFloatParameter>'''

        plugin = '<AuPluginDevice Id="5"><PluginDesc><AuPluginInfo><Name Value="Example Synth"/>' \
                 '</AuPluginInfo></PluginDesc><ParameterList>' + ''.join(
                     parameter(name, target) for name, target in
                     [("Tone", 41), ("Decay", 42), ("Sustain", 43), (" Hold ", 44), ("Other", 45)]
                 ) + '</ParameterList><ModulationTarget Id="44"/></AuPluginDevice>'
        tone = event(0, 0, CurveControl1X=1/3, CurveControl1Y=0,
                     CurveControl2X=2/3, CurveControl2Y=1)
        automation = envelopes(
            envelope(41, tone, event(4, 1)), envelope(42, event(0, 0), event(4, 1)),
            envelope(43, event(0, 1), event(4, 0)),
            envelope(44, event(-63072000, 0, "Enum"), event(2, 1, "Enum")),
            envelope(99, event(0, "false", "Bool")),
        )
        source = track("Midi", 7, "", chain=devices(plugin), envelopes=automation)
        mapping = self.root / "controls.json"
        rules = [{"source_track_id": "7", "source_device_id": "5", "source_parameter_name": name,
                  "target": target, "calibration": anchors, "interpolation": interpolation}
                 for name, target, anchors, interpolation in [
                     ("Tone", "filter1.cutoff", [[0, 100], [1, 6400]], "exponential"),
                     ("Decay", "env1.decay", [[0, 0.01], [0.25, 0.1], [1, 1]], "linear"),
                     ("Sustain", "env1.sustain", [[0, 0.2], [1, 0.8]], "linear")]]
        mapping.write_text(json.dumps(rules))
        options = ["--automation-map", str(mapping)] + self.patch_options()
        self.load(self.convert(source, *options))
        for beat, cutoff, decay, sustain in [(1, 100 * 64 ** 0.15625, 0.1, 0.65),
                                            (3, 100 * 64 ** 0.84375, 0.7, 0.35),
                                            (4, 6400, 1, 0.2)]:
            rows = self.check_ff("automation", "list", "t1", "--at", str(beat))["tracks"][0]["lanes"]
            values = {row["target"]: row["value"] for row in rows if row["status"] == "active"}
            self.assertAlmostEqual(values["filter1.cutoff"], cutoff, delta=cutoff * 0.006)
            self.assertAlmostEqual(values["env1.decay"], decay, delta=0.001)
            self.assertAlmostEqual(values["env1.sustain"], sustain, delta=0.001)
        report = self.manifest()
        self.assertEqual(report["counts"]["mapped_envelopes"], 3)
        self.assertEqual(report["counts"]["unmapped_events"], 3)
        cutoff, = [lane for lane in report["lanes"] if lane["target"] == "filter1.cutoff"]
        self.assertEqual(cutoff["source_curves"], 1)
        self.assertGreater(cutoff["sampled_points"], 0)
        hold, unknown = [row for row in report["envelopes"] if row["status"] == "unmapped"]
        self.assertEqual((hold["source_track_id"], hold["device"], hold["parameter_name"], hold["parameter_id"]),
                         ("7", {"type": "AuPluginDevice", "id": "5", "name": "Example Synth"}, " Hold ", "144"))
        self.assertEqual(hold["events"][0], {"type": "EnumEvent", "Time": "-63072000", "Value": "0"})
        self.assertEqual(unknown["reason"], "unknown target ID")

    @unittest.skipUnless(FF, "FAST_FORWARD required to validate native targets")
    def test_explicit_mapping_rejects_unknown_native_patch_control(self):
        plugin = f'<PluginDevice Id="5">{control("Tone", 0, 41)}</PluginDevice>'
        source = track("Midi", 7, "", chain=devices(plugin), envelopes=envelopes(envelope(41, event(0, 0))))
        mapping = self.root / "controls.json"
        mapping.write_text(json.dumps([{"source_track_id": "7", "source_device_id": "5",
                                        "source_parameter_name": "Tone", "target": "filter99.cutoff",
                                        "calibration": [[0, 100], [1, 6400]]}]))
        result = self.convert(source, "--automation-map", str(mapping), *self.patch_options())
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("filter99.cutoff is not an automatable native patch target", result.stderr)
        self.assertFalse(self.project.exists())
        self.assertEqual(self.manifest()["counts"]["unmapped_envelopes"], 1)

    @unittest.skipUnless(FF, "FAST_FORWARD required to validate native targets")
    def test_narrow_calibration_knot_does_not_disappear_between_curve_probes(self):
        plugin = f'<PluginDevice Id="5">{control("Tone", 0, 41)}</PluginDevice>'
        source = track("Midi", 7, "", chain=devices(plugin),
                       envelopes=envelopes(envelope(41, event(0, 0), event(8, 1))))
        mapping = self.root / "controls.json"
        mapping.write_text(json.dumps([{"source_track_id": "7", "source_device_id": "5",
                                        "source_parameter_name": "Tone", "target": "env1.sustain",
                                        "calibration": [[0, 0], [0.029, 0], [0.03, 1], [0.031, 0], [1, 0]]}]))
        self.load(self.convert(source, "--automation-map", str(mapping), *self.patch_options()))
        for tick in (223, 226, 230, 234, 239):
            level = max(0, 1 - abs(tick / (960 * 8) - 0.03) / 0.001)
            rows = self.check_ff("automation", "list", "t1", "--at", str(tick / 960))["tracks"][0]["lanes"]
            self.assertAlmostEqual(rows[0]["value"], level, delta=0.001)

    @unittest.skipUnless(FF, "FAST_FORWARD required to validate native targets")
    def test_calibration_accepts_plateau_at_upper_anchor_but_not_outside(self):
        plugin = f'<PluginDevice Id="5">{control("Sustain", 0, 41)}{control("Decay", 0, 42)}</PluginDevice>'
        automation = envelopes(
            envelope(41, event(0, 0.8), event(0.11, 0.8), event(1.11, 0.4)),
            envelope(42, event(0, 0.8), event(1, 0.800001)),
        )
        source = track("Midi", 7, "", chain=devices(plugin), envelopes=automation)
        mapping = self.root / "controls.json"
        mapping.write_text(json.dumps([
            {"source_track_id": "7", "source_device_id": "5", "source_parameter_name": name,
             "target": target, "calibration": [[0, 0.01], [0.8, 0.8]]}
            for name, target in [("Sustain", "env1.sustain"), ("Decay", "env1.decay")]
        ]))
        self.load(self.convert(source, "--automation-map", str(mapping), *self.patch_options()))
        for beat, expected in [(0.05, 0.8), (0.61, 0.6025), (2, 0.405)]:
            lanes = self.check_ff("automation", "list", "t1", "--at", str(beat))["tracks"][0]["lanes"]
            self.assertEqual([lane["target"] for lane in lanes], ["env1.sustain"])
            self.assertAlmostEqual(lanes[0]["value"], expected, delta=0.001)
        unmapped, = [row for row in self.manifest()["envelopes"] if row["status"] == "unmapped"]
        self.assertEqual(unmapped["parameter_name"], "Decay")
        self.assertEqual(unmapped["reason"], "source value outside calibration anchors; no extrapolation")

    def test_repeated_fades_keep_late_anchors_and_accuracy(self):
        events = [event(0, 1)]
        for bar in range(1, 129):
            events.extend((event(4 * bar, 0), event(4 * bar, 1)))
        volume = envelope(20, *events, event(4608, 0))
        self.load(self.convert(track("Audio", 7, "", envelopes=envelopes(volume))))
        report = self.manifest()
        self.assertEqual(report["counts"]["mapped_events"], 258)
        lane, = report["lanes"]
        self.assertEqual(lane["target"], "volume")
        self.assertEqual(lane["sampling_limited_segments"], 0)
        if FF:
            for beat, db in [(2, -6.0206), (510, -6.0206), (512 - 1 / 960, -60),
                             (512, 0), (2560, -6.0206), (4608, -60)]:
                row, = self.check_ff("automation", "list", "t1", "--at", str(beat))["tracks"][0]["lanes"]
                self.assertAlmostEqual(row["value"], db, delta=0.05)

    def test_sampling_limit_reports_underfit_without_losing_anchors(self):
        def value(time, before=False):
            return float((time / 256) ** 2)

        points, facts = sample([Decimal(128), Decimal(256)], value, lambda beat: round(beat * 960),
                               960, (0, 1), 1e-12)
        self.assertEqual(facts["sampling_limited_segments"], 2)
        anchors = {p["beat"]: p["value"] for p in points if p["beat"] in (0, 128, 256)}
        self.assertEqual(anchors, {0: 0, 128: 0.25, 256: 1})

    def patch_options(self):
        mapping = self.root / "patches.json"
        mapping.write_text(json.dumps({"7": "init"}))
        return ["--patch-map", str(mapping)]

    def manifest(self):
        return json.loads((self.output / "example.manifest.json").read_text())["automation"]


if __name__ == "__main__":
    unittest.main()
