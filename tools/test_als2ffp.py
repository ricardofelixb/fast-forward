"""Synthetic, end-to-end tests for the standalone Live converter."""
import gzip
import json
import os
import math
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest
import wave


CONVERTER = Path(os.environ.get("ALS2FFP", Path(__file__).with_name("als2ffp.py")))
FF = os.environ.get("FAST_FORWARD")


def midi_clip(start, end, body="", loop=""):
    return f'''<MidiClip><CurrentStart Value="{start}"/><CurrentEnd Value="{end}"/>
      <Loop><LoopStart Value="0"/><LoopEnd Value="128"/>{loop}</Loop>{body}</MidiClip>'''


def audio_clip(clip_id, start, end, file, seconds, options="", loop="", relative=""):
    return f'''<AudioClip Id="{clip_id}"><CurrentStart Value="{start}"/><CurrentEnd Value="{end}"/>
      <Loop><LoopStart Value="0"/><LoopEnd Value="1"/>{loop}</Loop>{options}
      <SampleRef><FileRef><Path Value="{file}"/><RelativePath Value="{relative}"/></FileRef>
      <DefaultDuration Value="{int(seconds * 8000)}"/><DefaultSampleRate Value="8000"/>
      </SampleRef></AudioClip>'''


def tone(path, seconds, hz=220, onset=0):
    path.parent.mkdir(parents=True, exist_ok=True)
    with wave.open(str(path), "wb") as wav:
        wav.setparams((1, 2, 8000, 0, "NONE", "not compressed"))
        wav.writeframes(b"".join(struct.pack("<h", int(5000 * math.sin(i * hz * math.tau / 8000)) if i >= onset * 8000 else 0)
                                 for i in range(int(seconds * 8000))))


def track(kind, track_id, clips, mixer="", chain="", group="-1", envelopes="", output=""):
    lane = "ClipTimeable" if kind == "Midi" else "Sample"
    return f'''<{kind}Track Id="{track_id}"><Name><EffectiveName Value="Example"/></Name>
      <TrackGroupId Value="{group}"/>{envelopes}<DeviceChain><Mixer>
      {mixer or '<Volume><Manual Value="1"/><AutomationTarget Id="20"/></Volume>'}
      <Speaker><Manual Value="true"/></Speaker></Mixer>{chain}{output}
      <MainSequencer><{lane}><ArrangerAutomation><Events>{clips}</Events>
      </ArrangerAutomation></{lane}></MainSequencer></DeviceChain></{kind}Track>'''


def make_mp3(wav, mp3):
    tone(wav, 2)
    mp3.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(["ffmpeg", "-v", "error", "-i", wav, mp3], check=True)
    duration = subprocess.check_output(["ffprobe", "-v", "error", "-show_entries", "stream=duration",
                                        "-of", "csv=p=0", mp3], text=True)
    return float(duration.strip()), mp3.stat().st_size


class Conversion(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.source = self.root / "input.als"
        self.source_project = self.root / "source-project"
        self.source_project.mkdir()
        self.output = self.root / "output"
        self.project = self.output / "example.ffp"

    def convert(self, tracks, *args, live_settings=""):
        self.source.write_bytes(gzip.compress(f'''<Ableton MinorVersion="11.0_1"><LiveSet>
          <MasterTrack><DeviceChain><Mixer><Volume><Manual Value="1"/></Volume>
          <Tempo><Manual Value="120"/></Tempo></Mixer></DeviceChain></MasterTrack>
          {live_settings}<Transport/><Tracks>{tracks}</Tracks></LiveSet></Ableton>'''.encode()))
        return subprocess.run([sys.executable, CONVERTER, self.source, self.source_project,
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
        self.assertEqual([p["beat"] for p in points], [0, 3839 / 960, 4])
        self.assertAlmostEqual(points[1]["value"], -12.0412, places=4)
        self.assertAlmostEqual(points[2]["value"], -6.0206, places=4)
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

    @unittest.skipUnless(FF and shutil.which("ffmpeg") and shutil.which("ffprobe"), "CLI and FFmpeg required")
    def test_group_mixer_follows_audio_output_not_folder_membership(self):
        master = '<AudioOutputRouting><Target Value="AudioOut/Master"/></AudioOutputRouting>'
        group = '<AudioOutputRouting><Target Value="AudioOut/GroupTrack"/></AudioOutputRouting>'
        outer = f'''<GroupTrack Id="2"><DeviceChain>{master}<Mixer>
          <Volume><Manual Value="0.25"/></Volume><Speaker><Manual Value="false"/></Speaker>
          </Mixer></DeviceChain></GroupTrack>'''
        inner = f'''<GroupTrack Id="3"><TrackGroupId Value="2"/><DeviceChain>{master}<Mixer>
          <Volume><Manual Value="0.5"/></Volume></Mixer></DeviceChain></GroupTrack>'''
        tone(self.source_project / "tone.wav", 1)

        def leaf(i, parent, output):
            clip = audio_clip(i, i, i + 1, "/old/tone.wav", 1)
            return track("Audio", 10 + i, clip, group=parent, output=output)

        tracks = outer + inner + leaf(0, "2", master) + leaf(1, "3", group) + leaf(2, "2", group)
        bypass, through_inner, through_outer = self.load(self.convert(tracks))["tracks"]
        self.assertFalse(self.check_ff("measure", "--to", "1", "--tail", "0")["silent"])
        self.assertFalse(self.check_ff("measure", "--from", "1", "--to", "2", "--tail", "0")["silent"])
        self.assertTrue(self.check_ff("measure", "--from", "2", "--to", "3", "--tail", "0")["silent"])
        self.assertEqual(bypass["volume_db"], 0)
        self.assertAlmostEqual(through_inner["volume_db"], -6.0206, places=4)
        self.assertAlmostEqual(through_outer["volume_db"], -12.0412, places=4)

    @unittest.skipUnless(shutil.which("ffmpeg") and shutil.which("ffprobe"), "FFmpeg required")
    def test_media_resolution_refuses_short_and_ambiguous_candidates(self):
        samples = self.root / "samples"
        tone(samples / "Two  Words.wav", 2)
        tone(samples / "Wrong Length.wav", 0.25)
        tone(samples / "a" / "duplicate.wav", 1)
        tone(samples / "b" / "duplicate.wav", 1)
        tone(samples / "replacement.wav", 1)
        tone(self.root / "outside.wav", 1)
        (self.source_project / "escape.wav").symlink_to(self.root / "outside.wav")
        clips = audio_clip(1, 0, 1, "/old/Two Words.wav", 2,
                           '<SampleVolume Value="0.5"/>', '<StartRelative Value="0.75"/>')
        clips += audio_clip(2, 1, 2, "/old/Wrong Length.m4a", 4)
        clips += audio_clip(3, 2, 3, "/old/duplicate.wav", 1)
        clips += audio_clip(4, 3, 4, "/old/replacement.m4a", 1)
        clips += audio_clip(5, 4, 5, "/old/escape.wav", 1, relative="escape.wav")
        data = self.load(self.convert(track("Audio", 9, clips), str(samples)))
        first, second = data["tracks"][0]["clips"]
        self.assertEqual((first["start"], first["audio"]["offset"], first["audio"]["seconds"]), (0, 0.75, 2))
        self.assertAlmostEqual(first["audio"]["gain_db"], -6.0206, places=4)
        self.assertEqual(second["start"], 3)
        events = {(i["category"], i.get("source_clip_id")) for i in self.manifest()["issues"]
                  if i["source_track_id"] == "9"}
        self.assertTrue({("missing", "2"), ("ambiguous", "3"), ("substituted", "4"), ("missing", "5")} <= events)
        if FF:
            self.check_ff("state")
            self.assertFalse(self.check_ff("measure", "--track", "t1", "--to", "1")["silent"])

    @unittest.skipUnless(shutil.which("ffmpeg") and shutil.which("ffprobe"), "FFmpeg required")
    def test_exact_lossy_path_and_size_tolerate_decoder_duration_difference(self):
        duration, size = make_mp3(self.root / "tone.wav", self.source_project / "source.mp3")

        def reference(relative, byte_size, difference):
            clip = audio_clip(1, 0, 1, "/old/source.mp3", duration + difference, relative=relative)
            return clip.replace("</FileRef>", f'<OriginalFileSize Value="{byte_size}"/></FileRef>')

        tracks = (track("Audio", 20, reference("source.mp3", size, 0.102))
                  + track("Audio", 55, reference("source.mp3", size + 1, 0.102))
                  + track("Audio", 56, reference("", size, 0.102))
                  + track("Audio", 57, reference("source.mp3", size, 0.260)))
        data = self.load(self.convert(tracks))
        self.assertEqual([len(t["clips"]) for t in data["tracks"]], [1, 0, 0, 0])
        events = {(i["category"], i["source_track_id"]) for i in self.manifest()["issues"]}
        self.assertTrue({("adjusted", "20"), ("missing", "55"), ("missing", "56"), ("missing", "57")} <= events)
        if FF:
            self.assertFalse(self.check_ff("measure", "--track", "t1", "--to", "1")["silent"])

    @unittest.skipUnless(shutil.which("ffmpeg") and shutil.which("ffprobe"), "FFmpeg required")
    def test_exact_relative_media_under_search_roots_must_be_unique(self):
        roots = self.root / "first", self.root / "second"
        source = roots[0] / "unique/source.mp3"
        duration, size = make_mp3(self.root / "tone.wav", source)
        for root in roots:
            path = root / "duplicate/source.mp3"
            path.parent.mkdir(parents=True)
            shutil.copyfile(source, path)

        def reference(directory, clip_id, start):
            clip = audio_clip(clip_id, start, start + 1, "/old/source.mp3", duration + 0.102,
                              relative=f"{directory}/source.mp3")
            return clip.replace("</FileRef>", f'<OriginalFileSize Value="{size}"/></FileRef>')

        clips = reference("unique", 1, 0) + reference("duplicate", 2, 1)
        imported = self.load(self.convert(track("Audio", 9, clips), *roots))["tracks"][0]["clips"]
        self.assertEqual([c["start"] for c in imported], [0])
        issues = [(i.get("source_clip_id"), i["category"]) for i in self.manifest()["issues"]]
        self.assertIn(("1", "adjusted"), issues)
        self.assertIn(("2", "ambiguous"), issues)
        self.assertNotIn(("2", "adjusted"), issues)

    @unittest.skipUnless(FF and shutil.which("ffmpeg") and shutil.which("ffprobe"), "CLI and FFmpeg required")
    def test_unwarped_transpose_changes_speed_and_source_coordinates(self):
        tone(self.source_project / "late.wav", 2, onset=1.5)
        pitch = '<PitchCoarse Value="12"/>'
        clip = audio_clip(1, 0, 2, "/old/late.wav", 2, pitch)
        loop = '<StartRelative Value="0.5"/><LoopOn Value="true"/>'
        clip += audio_clip(2, 2, 4, "/old/late.wav", 2, pitch, loop)
        clips = self.load(self.convert(track("Audio", 9, clip)))["tracks"][0]["clips"]
        self.assertTrue(self.check_ff("measure", "--to", "1.25", "--tail", "0")["silent"])
        loud = self.check_ff("measure", "--from", "1.55", "--to", "2", "--tail", "0")
        self.assertFalse(loud["silent"])
        self.assertAlmostEqual(loud["centroid_hz"], 440, delta=50)
        self.assertAlmostEqual(clips[0]["audio"]["seconds"], 1, delta=0.001)
        self.assertEqual(clips[0]["audio"]["pitch_cents"], 0)
        self.assertEqual([(c["start"], c["length"], c["audio"]["offset"]) for c in clips[1:]],
                         [(2, 0.5, 0.25), (2.5, 1, 0), (3.5, 0.5, 0)])

    @unittest.skipUnless(all(map(shutil.which, ("ffmpeg", "ffprobe", "rubberband"))), "audio tools required")
    def test_nonlinear_warp_places_loop_offsets_on_the_stretched_file(self):
        tone(self.source_project / "source.wav", 2)
        warp = '''<IsWarped Value="true"/><PitchCoarse Value="3"/><PitchFine Value="4"/>
          <WarpMarkers><WarpMarker BeatTime="0" SecTime="0"/>
          <WarpMarker BeatTime="2" SecTime="0.25"/>
          <WarpMarker BeatTime="4" SecTime="2"/></WarpMarkers>'''
        loop = '<StartRelative Value="0.5"/><LoopOn Value="true"/>'
        clips = audio_clip(1, 0, 1.5, "/old/source.wav", 2, warp, loop)
        data = self.load(self.convert(track("Audio", 9, clips)))
        first, second = data["tracks"][0]["clips"]
        self.assertEqual((first["start"], first["length"], second["start"], second["length"]),
                         (0, 0.5, 0.5, 1))
        self.assertEqual((first["audio"]["offset"], second["audio"]["offset"]), (0.25, 0))
        self.assertEqual(first["audio"]["pitch_cents"], 304)
        self.assertEqual(first["audio"]["source_tempo"], 120)
        self.assertAlmostEqual(first["audio"]["seconds"], 2, delta=0.05)
        if FF:
            self.assertFalse(self.check_ff("measure", "--track", "t1", "--to", "1")["silent"])

    @unittest.skipUnless(FF, "set FAST_FORWARD to the current CLI")
    def test_external_patch_map_assigns_only_the_requested_source_track(self):
        patch_map = self.root / "patches.json"
        patch_map.write_text('{"7": "factory:sub-bass"}')
        body = '''<Notes><KeyTracks><KeyTrack><MidiKey Value="48"/><Notes>
          <MidiNoteEvent Time="0" Duration="1" Velocity="100" IsEnabled="true"/>
          </Notes></KeyTrack></KeyTracks></Notes>'''
        clips = midi_clip(0, 2, body)
        result = self.convert(track("Midi", 9, clips) + track("Midi", 7, clips),
                              "--patch-map", str(patch_map))
        self.load(result)
        self.assertTrue(self.check_ff("measure", "--track", "t1", "--to", "1")["silent"])
        self.assertFalse(self.check_ff("measure", "--track", "t2", "--to", "1")["silent"])
        self.assertTrue(any(i["source_track_id"] == "7" and i["category"] == "substituted"
                            for i in self.manifest()["issues"]))

    def test_unrepresentable_note_and_deferred_clip_edits_are_reported(self):
        clips = midi_clip(0, 2, '''<Notes><KeyTracks><KeyTrack><MidiKey Value="48"/><Notes>
          <MidiNoteEvent Time="1" Duration="0.0001" Velocity="100" IsEnabled="true"/>
          </Notes></KeyTrack></KeyTracks></Notes>
          <Envelopes><Envelopes><ClipEnvelope Id="4"/></Envelopes></Envelopes>''')
        data = self.load(self.convert(track("Midi", 7, clips)))
        self.assertEqual(data["tracks"][0]["clips"][0]["notes"], [])
        issues = [i["detail"] for i in self.manifest()["issues"] if i["source_track_id"] == "7"]
        self.assertIn("note cannot be represented on the Fast Forward grid", issues)
        self.assertIn("clip envelopes", issues)

    def test_incomplete_live_set_reports_why_it_cannot_convert(self):
        self.source.write_text('<Ableton MinorVersion="11.0_1"><LiveSet/></Ableton>')
        result = subprocess.run([sys.executable, CONVERTER, self.source, self.source_project,
                                 self.output, "example"], capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(self.project.exists())
        self.assertNotIn("Traceback", result.stderr)
        self.assertIn("missing MasterTrack", self.manifest()["issues"][0]["detail"])

    def test_sub_tick_source_overlap_fails_without_publishing_project(self):
        result = self.convert(track("Midi", 7, midi_clip(0, 1) + midi_clip("0.9999", 2)))
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(self.project.exists())
        self.assertEqual(self.manifest()["status"], "failed")
        self.assertTrue(any(i["category"] == "overlap" and i["source_track_id"] == "7"
                            for i in self.manifest()["issues"]))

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
