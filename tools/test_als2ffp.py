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
