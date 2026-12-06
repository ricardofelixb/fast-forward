# e12s02: Turn a synthetic sung phrase into note edges

## Requirements
ADDED: Feed consecutive mono spans to a fixed-capacity analysis window in ff-dsp. Attach route generation and first input frame to each span; a decision carries the exclusive end frame of its final analysis window, not an inferred vocal onset. Reset on generation, gap, rate change or discontinuity. Never combine samples across a reset. Reason for depth: a single state machine owns the candidate, held pitch and counters independently of callback sizes.

Round 69 + 12 log2(f/440) to nearest semitone. Start after two consecutive agreeing hops with RMS >= -42 dBFS and clarity >= 0.85; hold down to -48 dBFS and 0.75. Define clarity as 1 minus normalized difference for YIN, normalized peak for McLeod. Retain held pitch within ±65 cents; outside it require two agreeing start-quality hops on the new pitch. Three consecutive unvoiced/below-hold hops release. Reset counters on interrupted runs. At a switch emit off then on at the same decision frame. Velocity 100, off 0. Reset releases at most one held note immediately, clears window and requires a fresh attack. Never flood repeated holds.

Accepted limits: pitches below MIDI 36 or above 84 need not track. Rearticulation on the same pitch needs a detectable gap. No configurable thresholds in v1.

## 17. Acceptance
At all s01 rates run a one-second A3, ±35 cent 5 Hz vibrato, a legato step to B3, a silent gap and B3 again. Assert exact edge order/count, fixed velocity, no chatter. Feed alternating near-threshold hops, a single bad hop, sub-threshold tones and seeded noise. Test hysteresis boundaries directly as well as from PCM. From known tone, step and silence boundaries, each decision within 100 ms of source frames, no anticipatory edges. Replay with 1, 127, 1024 and irregular span sizes and compare frame-stamped edges exactly. Reset mid-hold, skip frames and restart indices on new generation: one off, no stale on. This bounds algorithmic evidence time only, not scheduling, output buffering or hardware round trip.
