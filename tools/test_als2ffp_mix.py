"""Exercise the Live mixer translation through the converter and Fast Forward."""

import json
import math
import unittest
import wave

import test_als2ffp as fixture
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
        group = track("Group", 7, "", mixer(send(1, 0.125, 40)), envelopes=envelopes(ride))
        note = ('<Notes><KeyTracks><KeyTrack><MidiKey Value="60"/><Notes>'
                '<MidiNoteEvent Time="0" Duration="2" Velocity="100"/>'
                '</Notes></KeyTrack></KeyTracks></Notes>')
        member = track("Midi", 8, midi_clip(0, 3, note), mixer(send(1, 0.125, 41)), group="7")
        reverb = track("Return", 9, "", chain=devices(
            f'<Reverb Id="1">{control("MixDirect", 1, 42)}{control("DecayTime", 1000, 43)}</Reverb>'))
        delay = track("Return", 10, "", chain=devices(
            f'<Delay Id="2">{control("DryWet", 1, 44)}{control("Feedback", 0.5, 45)}'
            '<DelayLine_SyncL><Manual Value="true"/></DelayLine_SyncL>'
            '<DelayLine_SyncR><Manual Value="true"/></DelayLine_SyncR>'
            '<DelayLine_SyncedSixteenthL><Manual Value="2"/></DelayLine_SyncedSixteenthL>'
            '<DelayLine_SyncedSixteenthR><Manual Value="2"/></DelayLine_SyncedSixteenthR></Delay>'))
        data = self.load(self.convert(group + member + reverb + delay))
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
        mapped = next(row for row in self.report()["automation"]["envelopes"]
                      if row["automation_target_id"] == "40")
        self.assertEqual(mapped["destinations"], [{"owner": "t1", "target": "send.r2"}])
        if FF:
            # A disk edit loads and rewrites the imported project through the native model.
            self.check_ff("track", "mute", "t1", "off")
            self.check_ff("state")
            lane = next(row for row in self.check_ff("automation", "list", "t1", "--at", "1")
                        ["tracks"][0]["lanes"] if row["target"] == "send.r2")
            self.assertFalse(lane["unresolved"])
            self.assertAlmostEqual(lane["value"], 20 * math.log10(0.6875), delta=0.05)
            rendered = self.output / "render.wav"
            self.check_ff("render", str(rendered), "--to", "3", "--tail", "0.25", "--bits", "16")
            with wave.open(str(rendered)) as wav:
                self.assertTrue(any(wav.readframes(wav.getnframes())))
            measured = self.check_ff("measure", "--return", "r2", "--to", "3")
            self.assertIsNotNone(measured["peak_dbfs"])


if __name__ == "__main__":
    unittest.main()
