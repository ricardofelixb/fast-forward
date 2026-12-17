"""Explicit source values to units of validated Fast Forward patch controls."""

from bisect import bisect_right
import json
from math import exp, isfinite, log
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from als2ffp_envelope import lerp


SELECTOR = ("source_track_id", "source_device_id", "source_parameter_name")
REQUIRED = {*SELECTOR, "target", "calibration"}
OPTIONAL = {"interpolation", "source_target_id"}


def rules(path):
    mapping = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(mapping, list):
        raise ValueError("automation map must be an array of calibration rules")
    for index, rule in enumerate(mapping, 1):
        if (not isinstance(rule, dict) or not REQUIRED <= rule.keys() or
                rule.keys() - REQUIRED - OPTIONAL or
                any(not isinstance(rule[k], str) or not rule[k].strip() for k in rule if k != "calibration")):
            raise ValueError(f"invalid automation rule {index}: expected source selector, target and calibration")
        yield rule


def native_targets(project, track):
    # Probe just the assigned native patch, without track inserts, audio files or CLAP devices.
    if track["kind"] != "notes" or not isinstance(track.get("patch"), str):
        raise ValueError("automation calibration requires a note track with a native patch")
    probe_track = {key: track[key] for key in ("id", "name", "kind", "volume_db", "pan", "muted", "soloed", "patch")}
    probe_track.update(sends=[], automation=[], clips=[])
    probe = {**project, "tracks": [probe_track], "returns": [], "master": {"volume_db": 0, "limiter": True}}
    with TemporaryDirectory(prefix="als2ffp-targets-") as directory:
        path = Path(directory) / "targets.ffp"
        path.write_text(json.dumps(probe, allow_nan=False), encoding="utf-8")
        command = [os.environ.get("FAST_FORWARD", "fast-forward"), "-p", str(path), "--json",
                   "automation", "targets", track["id"], "--all"]
        try:
            result = subprocess.run(command, capture_output=True, text=True, timeout=30)
        except subprocess.TimeoutExpired as error:
            raise ValueError("Fast Forward automation discovery timed out") from error
        if result.returncode:
            raise ValueError(f"Fast Forward automation discovery failed: {result.stdout.strip() or result.stderr.strip()}")
        return {row["target"]: row for row in json.loads(result.stdout)["targets"] if "." in row["target"]}


class Calibration:
    def __init__(self, rule, target, stepped):
        self.mode = rule.get("interpolation", "linear")
        anchors = rule["calibration"]
        if (self.mode not in ("linear", "exponential") or not isinstance(anchors, list) or len(anchors) < 2 or
                any(not isinstance(pair, list) or len(pair) != 2 or
                    any(type(n) not in (int, float) or abs(n) > 1e12 or not isfinite(n) for n in pair)
                    for pair in anchors)):
            raise ValueError("calibration needs at least two finite [source, target] pairs and valid interpolation")
        self.x, self.y = zip(*anchors)
        if any(a >= b for a, b in zip(self.x, self.x[1:])):
            raise ValueError("calibration source anchors must be strictly increasing")
        self.bounds = target["min"], target["max"]
        if any(not self.bounds[0] <= y <= self.bounds[1] for y in self.y):
            raise ValueError(f"calibration output outside {target['target']} range {self.bounds}")
        if self.mode == "exponential" and min(self.y) <= 0:
            raise ValueError("exponential calibration needs positive output anchors")
        if target["stepped"] and (not stepped or any(y != round(y) for y in self.y)):
            raise ValueError("stepped native targets require discrete events and integer output values")
        self.stepped = target["stepped"]
        self.exponential = target["scale"] == "exponential"
        self.tolerance = 0.0025 if self.exponential else min(0.0005, (self.bounds[1] - self.bounds[0]) / 2000)

    def __call__(self, source):
        if not self.x[0] <= source <= self.x[-1]:
            raise ValueError("source value outside calibration anchors; no extrapolation")
        right = bisect_right(self.x, source)
        left = right - 1
        if source == self.x[left]:
            return self.y[left]
        if self.stepped:
            raise ValueError("stepped calibration requires an anchor for every source state")
        u = (source - self.x[left]) / (self.x[right] - self.x[left])
        a, b = self.y[left], self.y[right]
        return exp(lerp(log(a), log(b), u)) if self.mode == "exponential" else lerp(a, b, u)
