"""Live envelope time and interpolation, independent of mixer or patch controls."""

from bisect import bisect_left, bisect_right
from collections import defaultdict
from decimal import Decimal, InvalidOperation
from math import ceil, floor, isfinite, log


INITIAL_TIME = Decimal(-63072000)
CURVE_KEYS = tuple(f"CurveControl{i}{axis}" for i in (1, 2) for axis in "XY")
MAX_FIT_POINTS = 8192  # Adaptive samples per interval between anchors.


def numeric(value):
    if value in ("true", "false"):
        return float(value == "true")
    number = float(value)
    if not isfinite(number):
        raise ValueError("nonfinite automation value")
    return number


def lerp(a, b, fraction):
    return (1 - fraction) * a + fraction * b


def bezier(fraction, handles):
    def cubic(u, a, b):
        v = 1 - u
        return 3 * u * v * (v * a + u * b) + u ** 3

    x1, y1, x2, y2 = handles
    lo, hi = 0.0, 1.0
    for _ in range(42):
        u = (lo + hi) / 2
        if cubic(u, x1, x2) < fraction:
            lo = u
        else:
            hi = u
    return cubic((lo + hi) / 2, y1, y2)


class Envelope:
    def __init__(self, events, initial, step=False):
        kinds = {e.tag for e in events}
        if len(kinds) != 1 or not kinds <= {"FloatEvent", "BoolEvent", "EnumEvent"}:
            raise ValueError("empty, mixed or unsupported automation events")
        self.step = step or kinds != {"FloatEvent"}
        self.initial = initial
        self.curves = 0
        self.duplicates = 0
        groups = defaultdict(list)
        for event in events:
            try:
                time = Decimal(event.attrib["Time"])
                if not time.is_finite() or abs(time) >= 10**12:
                    raise ValueError("unsupported automation time")
                raw = event.attrib["Value"]
                if (event.tag == "BoolEvent") != (raw in ("true", "false")):
                    raise ValueError("invalid boolean or numeric automation value")
                value = numeric(raw)
                controls = None
                if any(key in event.attrib for key in CURVE_KEYS):
                    controls = tuple(numeric(event.attrib[key]) for key in CURVE_KEYS)
                    if self.step or any(not 0 <= h <= 1 for h in controls):
                        raise ValueError("unsupported Live curve handles")
                    self.curves += 1
            except (KeyError, InvalidOperation) as error:
                raise ValueError("incomplete automation event") from error
            if time == INITIAL_TIME:
                self.initial = value
            else:
                groups[time].append((value, controls))
        self.times = sorted(groups)
        self.nodes = []
        for time in self.times:
            entries = groups[time]
            self.duplicates += len(entries) - 1
            self.nodes.append((entries[0][0], *entries[-1]))

    def at(self, time, before=False):
        i = (bisect_left if before else bisect_right)(self.times, time)
        if i == 0:
            return self.initial
        _, left, handles = self.nodes[i - 1]
        if self.step or i == len(self.times) or time == self.times[i - 1]:
            return left
        right = self.nodes[i][0]
        fraction = float((time - self.times[i - 1]) / (self.times[i] - self.times[i - 1]))
        value = lerp(left, right, bezier(fraction, handles) if handles and fraction < 1 else fraction)
        # In-range events must not overshoot a calibration anchor through rounding.
        return max(min(left, right), min(max(left, right), value))

    def crossings(self, values):
        if self.step:
            return
        for i, (start, end) in enumerate(zip(self.times, self.times[1:])):
            _, left, handles = self.nodes[i]
            right = self.nodes[i + 1][0]
            lo, hi = sorted((left, right))
            for value in values[bisect_right(values, lo):bisect_left(values, hi)]:
                fraction = (value - left) / (right - left)
                if handles:
                    x1, y1, x2, y2 = handles
                    fraction = bezier(fraction, (y1, x1, y2, x2))
                yield start + (end - start) * Decimal(fraction)


def sample(times, value, quantize, ppq, bounds, tolerance, exponential=False, knots=()):
    """Fit the target interpolator with editable points at unique nonnegative ticks."""
    low, high = bounds
    facts = dict(quantized_times=0, tick_collisions=0, jumps=0, jumps_at_start=0, sampled_points=0,
                 sampling_limited_segments=0, clipped=False, tolerance=tolerance,
                 error_unit="log_ratio" if exponential else "target_unit")

    def at(time, before=False):
        result = value(time, before)
        if not isfinite(result):
            raise ValueError("automation conversion produced a nonfinite value")
        facts["clipped"] |= not low <= result <= high
        return max(low, min(high, result))

    def beat(tick):
        return Decimal(tick) / ppq

    buckets = defaultdict(list)
    for time in sorted(set(times)):
        if time < 0:
            continue
        tick = quantize(time)
        facts["quantized_times"] += time * ppq != tick
        buckets[tick].append(time)
    anchors = {0: at(Decimal(0))}
    for tick, source in sorted(buckets.items()):
        facts["tick_collisions"] += len(source) - 1
        jumps = sum(at(time, True) != at(time) for time in source)
        facts["jumps"] += jumps
        if tick == 0:
            facts["jumps_at_start"] += jumps
        anchors[tick] = at(source[-1])
        if tick > 0 and jumps:
            # FF has no duplicate beats. Hold as far as it can, then take one tick to jump.
            anchors.setdefault(tick - 1, at(beat(tick - 1)))

    # Probe both ticks bracketing each calibration knot: even a very narrow turn can matter.
    for knot in knots:
        if knot < 0:
            continue
        for tick in (floor(knot * ppq), ceil(knot * ppq)):
            if tick not in anchors:
                anchors[tick] = at(beat(tick))
                facts["sampled_points"] += 1

    metric = log if exponential else float
    points = sorted(anchors.items())

    def fit(a, left, b, right):
        nonlocal remaining, limited
        span = b - a
        if span <= 1:
            return
        # Probe both shoulders as well as the midpoint, where S-curves can cross the chord.
        probes = sorted({a + span * i // 8 for i in range(1, 8)} - {a, b})
        l, r = metric(left), metric(right)
        values = {t: at(beat(t)) for t in probes}
        if any(abs(metric(y) - lerp(l, r, (t - a) / span)) > tolerance for t, y in values.items()):
            if not remaining:
                limited = True
                return
            remaining -= 1
            tick = a + span // 2
            y = values[tick]
            yield from fit(a, left, tick, y)
            yield tick, y
            yield from fit(tick, y, b, right)

    lane = [points[0]]
    for (a, left), (b, right) in zip(points, points[1:]):
        remaining, limited = MAX_FIT_POINTS, False
        lane.extend(fit(a, left, b, right))
        facts["sampled_points"] += MAX_FIT_POINTS - remaining
        facts["sampling_limited_segments"] += limited
        lane.append((b, right))
    return [{"beat": tick / ppq, "value": y} for tick, y in lane], facts
