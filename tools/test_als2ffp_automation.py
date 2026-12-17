"""End-to-end tests for editable Arrangement automation and its manifest."""

import json
import math
import unittest

import test_als2ffp as fixture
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
        if FF:
            for beat, amplitude in [(0, 0.5), (1, 0.625), (1919 / 960, 0.75 - 0.125 / 960),
                                    (2, 0.125), (3, 0.3125), (8, 0.5)]:
                row, = self.check_ff("automation", "list", "t1", "--at", str(beat))["tracks"][0]["lanes"]
                self.assertAlmostEqual(row["value"], 20 * math.log10(amplitude), delta=0.05)

    def manifest(self):
        return json.loads((self.output / "example.manifest.json").read_text())["automation"]


if __name__ == "__main__":
    unittest.main()
