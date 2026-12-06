# Original bass and lead voices

These graphs use only Fast Forward synthesis blocks. No samples or external preset settings were used.

## Bass

| Voice | Design and use |
| --- | --- |
| `reed-bass` | A key-tracked bandpass picks the body out of a square wave. A 24 ms onset and falling sustain make it work as a held bass under a sparse beat. |
| `sinking-root` | A separate pitch envelope drops a triangle from eleven semitones above the root over 180 ms. Leave room around the first note of a phrase so the fall is audible. |
| `felt-sub` | A sine with a quiet octave overtone fades in over 110 ms and releases slowly. Use for long roots under a busier midrange. |
| `bitten-low` | A resonant lowpass takes the top off a saw before drive adds bite back. The amp drops almost to silence in 145 ms for short offbeat accents. |
| `twin-grain` | Two asymmetric detunings on lowpassed saws beat against each other without a pitch LFO. Hold the note to hear the grain shift. |
| `hollow-step` | The bare square has an 85 ms decay to zero sustain: the hit stops even when the key stays down. Use as a repeating, sharply gated bass. |
| `round-knock` | A triangle drops four semitones over 34 ms, then the amp cuts the body off. It can double a kick without leaving a sustained note underneath. |
| `slow-throat` | The saw's resonant lowpass opens over half a second before settling partway back. Use a long note to hear the tone open rather than just the level rise. |
| `restless-floor` | A triangle LFO moves both the square's lowpass cutoff and amp gain at 4.1 Hz. Use it on held notes where the repeated motion can carry the rhythm. |
