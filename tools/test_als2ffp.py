"""Synthetic, end-to-end tests for the standalone Live converter."""
import gzip
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


CONVERTER = Path(os.environ.get("ALS2FFP", Path(__file__).with_name("als2ffp.py")))
FF = os.environ.get("FAST_FORWARD")


def midi_clip(start, end, body="", loop=""):
    return f'''<MidiClip><CurrentStart Value="{start}"/><CurrentEnd Value="{end}"/>
      <Loop><LoopStart Value="0"/><LoopEnd Value="128"/>{loop}</Loop>{body}</MidiClip>'''


def track(kind, track_id, clips, mixer="", chain="", group="-1", envelopes=""):
    lane = "ClipTimeable" if kind == "Midi" else "Sample"
    return f'''<{kind}Track Id="{track_id}"><Name><EffectiveName Value="Example"/></Name>
      <TrackGroupId Value="{group}"/>{envelopes}<DeviceChain><Mixer>
      {mixer or '<Volume><Manual Value="1"/><AutomationTarget Id="20"/></Volume>'}
      <Speaker><Manual Value="true"/></Speaker></Mixer>{chain}
      <MainSequencer><{lane}><ArrangerAutomation><Events>{clips}</Events>
      </ArrangerAutomation></{lane}></MainSequencer></DeviceChain></{kind}Track>'''


class Conversion(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.source = self.root / "input.als"
        self.output = self.root / "output"
        self.project = self.output / "example.ffp"

    def convert(self, tracks, *args):
        self.source.write_bytes(gzip.compress(f'''<Ableton MinorVersion="11.0_1"><LiveSet>
          <MasterTrack><DeviceChain><Mixer><Volume><Manual Value="1"/></Volume>
          <Tempo><Manual Value="120"/></Tempo></Mixer></DeviceChain></MasterTrack>
          <Transport/><Tracks>{tracks}</Tracks></LiveSet></Ableton>'''.encode()))
        return subprocess.run([sys.executable, CONVERTER, self.source, self.root,
                               self.output, "example", *args], capture_output=True, text=True)

    def load(self, result):
        self.assertEqual(result.returncode, 0, result.stderr)
        return json.loads(self.project.read_text())

    def check_ff(self, *args):
        result = subprocess.run([FF, "-p", self.project, "--json", *args],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr or result.stdout)
        return json.loads(result.stdout)

    def manifest(self):
        return json.loads(self.project.with_suffix(".manifest.json").read_text())

    def test_looped_midi_keeps_pitches_and_inherits_group_mix_without_plugin(self):
        group = '''<GroupTrack Id="2"><DeviceChain><Mixer>
          <Volume><Manual Value="0.5"/></Volume><Speaker><Manual Value="false"/></Speaker>
          </Mixer></DeviceChain></GroupTrack>'''
        mixer = '''<Volume><Manual Value="0.5"/><AutomationTarget Id="20"/></Volume>
          <Pan><Manual Value="-0.25"/></Pan>'''
        env = '''<AutomationEnvelopes><Envelopes><AutomationEnvelope>
          <EnvelopeTarget><PointeeId Value="20"/></EnvelopeTarget><Automation><Events>
          <FloatEvent Time="-63072000" Value="0.5"/><FloatEvent Time="4" Value="1"/>
          </Events></Automation></AutomationEnvelope></Envelopes></AutomationEnvelopes>'''
        plugin = '''<DeviceChain><Devices><PluginDevice><ProcessorState>do not copy</ProcessorState>
          </PluginDevice></Devices></DeviceChain>'''
        clips = '''<MidiClip Id="8"><CurrentStart Value="0.0006"/><CurrentEnd Value="2.0012"/>
          <Loop><LoopStart Value="1"/><LoopEnd Value="2.0003"/>
          <StartRelative Value="0.25"/><LoopOn Value="true"/></Loop>
          <Notes><KeyTracks><KeyTrack><MidiKey Value="62"/><Notes>
          <MidiNoteEvent Time="1.3004" Duration="0.0011" Velocity="91" IsEnabled="true"/>
          <MidiNoteEvent Time="1.5" Duration="0.25" Velocity="127" IsEnabled="false"/>
          </Notes></KeyTrack></KeyTracks></Notes></MidiClip>'''
        data = self.load(self.convert(group + track("Midi", 7, clips, mixer, plugin, "2", env)))
        leaf, = data["tracks"]
        self.assertTrue(leaf["muted"])
        self.assertAlmostEqual(leaf["volume_db"], -12.0412, places=4)
        self.assertEqual(leaf["pan"], -0.25)
        points = leaf["automation"][0]["points"]
        self.assertEqual([p["beat"] for p in points], [0, 4])
        self.assertAlmostEqual(points[1]["value"], -6.0206, places=4)
        self.assertEqual([c["span_ticks"] for c in leaf["clips"]], [720, 960, 240])
        notes = [n for c in leaf["clips"] for n in c["notes"]]
        self.assertEqual([(n["pitch"], n["vel"], round(n["length"] * 960)) for n in notes],
                         [(62, 91, 1), (62, 91, 1)])
        self.assertEqual(data["patches"], [{"name": leaf["patch"], "blocks": [], "cables": []}])
        self.assertNotIn("do not copy", self.project.read_text() + json.dumps(self.manifest()))
        self.assertTrue(any(i["source_track_id"] == "7" and i["category"] == "unsupported"
                            for i in self.manifest()["issues"]))
        if FF:
            self.check_ff("state")

    def test_adjacent_arrangement_clips_share_the_same_tick(self):
        clips = midi_clip("175.900728", "253.492067") + midi_clip("253.492067", "257")
        data = self.load(self.convert(track("Midi", 7, clips)))
        first, second = data["tracks"][0]["clips"]
        self.assertEqual(round(first["start"] * 960) + round(first["length"] * 960),
                         round(second["start"] * 960))
        if FF:
            self.check_ff("state")


if __name__ == "__main__":
    unittest.main()
