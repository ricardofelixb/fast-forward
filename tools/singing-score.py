#!/usr/bin/env python3
"""Replay local Vocadito audio through two builds and score chronological starts."""

import argparse
from array import array
import csv
from functools import cache
from io import StringIO
import math
from pathlib import Path
from statistics import median
import subprocess
import sys
from zipfile import ZipFile

GROUPS = {
    "investigation": (10,),
    "development": (2, 4, 6, 7, 11, 13, 18, 22, 23, 32, 35, 37),
    "held-out": (1, 5, 12, 14, 15, 19, 20, 21, 24, 25, 26, 27, 29, 30, 33, 34),
}
TIME_TOL = 0.100
PITCH_TOL = 0.8


def align(ref, actual, seconds, semitones):
    """Maximize correct pitch pairs, then any onset pairs, then minimize error."""
    @cache
    def best(i, j):
        if i == len(ref) or j == len(actual):
            return (0, 0, 0.0), ()
        options = [best(i + 1, j), best(i, j + 1)]
        error = abs(ref[i][0] - actual[j][0])
        if error <= seconds:
            (correct, pairs, neg_error), path = best(i + 1, j + 1)
            same = abs(ref[i][1] - actual[j][1]) <= semitones
            options.append(((correct + same, pairs + 1, neg_error - error), ((i, j),) + path))
        return max(options)

    path = best(0, 0)[1]
    best.cache_clear()
    return path


def references(archive, track):
    by_annotator = []
    for annotator in (1, 2):
        data = archive.read(f"Annotations/Notes/vocadito_{track}_notesA{annotator}.csv")
        by_annotator.append([
            (t, 69 + 12 * math.log2(hz / 440), t + duration)
            for row in csv.reader(StringIO(data.decode()))
            for t, hz, duration in [tuple(map(float, row))]
        ])
    a, b = by_annotator
    agreed = [
        ((at + bt) / 2, (ap + bp) / 2, min(aend, bend))
        for i, j in align(a, b, 0.035, 1.0)
        for (at, ap, aend), (bt, bp, bend) in [(a[i], b[j])]
        if abs(ap - bp) <= 1.0
    ]
    return a, b, agreed


def errors(ref, starts, consensus):
    pairs = align(ref, starts, TIME_TOL, PITCH_TOL)
    matched = {j for _, j in pairs}
    timings = [
        1_000 * (starts[j][0] - ref[i][0])
        for i, j in pairs if abs(ref[i][1] - starts[j][1]) <= PITCH_TOL
    ]
    extras = sum(
        j not in matched and (not consensus or any(t + TIME_TOL < start < end - 0.025
                                                   for t, _, end in ref))
        for j, (start, _) in enumerate(starts)
    )
    return len(ref) - len(pairs), extras, len(pairs) - len(timings), timings


def mix_click(pcm, bleed_db):
    """FF's 120 BPM click (20 ms, 1500/1000 Hz, -12 dBFS) with fixed attenuation."""
    samples = array("f", pcm)
    if sys.byteorder != "little":
        samples.byteswap()
    gain = 10 ** ((-12 + bleed_db) / 20)
    for beat, start in enumerate(range(0, len(samples), 24_000)):
        step = math.tau * (1_500 if beat % 4 == 0 else 1_000) / 48_000
        for i in range(min(960, len(samples) - start)):
            samples[start + i] += gain * math.sin(step * i)
    if sys.byteorder != "little":
        samples.byteswap()
    return samples.tobytes()


def report(label, starts, scores):
    timings = [dt for _, _, _, times in scores for dt in times]
    p90 = sorted(map(abs, timings))[math.ceil(len(timings) * 0.9) - 1] if timings else None
    delay = f"{median(timings):+.0f}/{p90:.0f}" if p90 is not None else "n/a"
    counts = [sum(row[i] for row in scores) for i in range(3)]
    print(f"{label}: {starts} starts; missed/extra/wrong {'/'.join(map(str, counts))}; "
          f"median/p90 onset ms {delay}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("archive", "before", "after", "output"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--group", choices=GROUPS, action="append")
    parser.add_argument("--bleed-db", type=float, help="mix FF click at this gain relative to output")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    with ZipFile(args.archive) as archive:
        for group in args.group or GROUPS:
            trials = [[], []]
            for track in GROUPS[group]:
                stem = f"vocadito_{track}"
                wav = archive.read(f"Audio/{stem}.wav")
                pcm = subprocess.run(
                    ["ffmpeg", "-nostdin", "-v", "error", "-i", "pipe:0", "-ac", "1",
                     "-ar", "48000", "-f", "f32le", "pipe:1"],
                    input=wav, stdout=subprocess.PIPE, check=True,
                ).stdout
                source = args.output / f"{stem}.f32"
                source.write_bytes(pcm if args.bleed_db is None else mix_click(pcm, args.bleed_db))
                refs = references(archive, track)
                for build, binary, results in zip(("before", "after"), (args.before, args.after), trials):
                    edges = args.output / f"{stem}-{build}.edges"
                    command = [binary.resolve(), source, edges]
                    if track == 10:
                        command.append(args.output / f"{stem}-{build}.csv")
                    subprocess.run(command, check=True)
                    starts = [(float(t), int(p)) for kind, t, p in map(str.split, edges.read_text().splitlines())
                              if kind == "on"]
                    results.append((len(starts), [errors(r, starts, i == 2) for i, r in enumerate(refs)]))
                source.unlink()
            for build, results in zip(("before", "after"), trials):
                for annotator, scores in zip(("A1", "A2", "agreed"), zip(*(rows for _, rows in results))):
                    report(f"{group} {build} {annotator}", sum(n for n, _ in results), scores)


if __name__ == "__main__":
    main()
