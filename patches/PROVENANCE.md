# Factory voice provenance

The 60 new voices were made for Fast Forward with its stock synthesis and effects blocks.
The graphs, names and settings were made for this library, without samples, reference audio,
external presets or other external sound sources. Ableton's [Working with the Browser](https://www.ableton.com/en/live-manual/12/working-with-the-browser/)
chapter was a reference for browsing interactions only, not for the sounds.

## Retained voices

These six graphs predate the library expansion. The commits identify where their files entered
this repository; the descriptions are based on the graphs, not on inferred authorship.

| Patch | Introduced in | Graph |
| --- | --- | --- |
| `init` | `61f0e31` | Saw through a wide-open filter and a short amp envelope. |
| `warm-pad` | `522a891` | Filtered triangle with a slow attack and reverb. |
| `sub-bass` | `522a891` | Sine tuned an octave down with a held amp envelope. |
| `pluck` | `522a891` | Triangle with a fast attack and almost no sustain. |
| `lead` | `522a891` | Square tuned an octave up, then driven. |
| `keys` | `522a891` | Sine and octave triangle with a falling envelope and light delay. |

## Basses and leads

Contributed by Ricardo Felix in `c5e02a1`. See the [render review](bass-and-lead.md).

### Bass

| Patch | Design and use |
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

### Lead

| Patch | Design and use |
| --- | --- |
| `narrow-beam` | A key-tracked highpass at 1.56 kHz strips the saw's body. Use it over a crowded mix when a melody needs the top end but not another strong fundamental. |
| `curled-wire` | A 5.4 Hz sine LFO bends the triangle by ±70 cents. Use a sustained note at the end of a phrase to expose the vibrato. |
| `split-flare` | A saw at −18 cents and a square at +23 cents beat under a shared lowpass. Use the shifting harmonics to fill space in a one-note hook. |
| `dry-edge` | A sine reinforces the saw before a fully wet drive soft-clips the combined peak. The quick amp release leaves a dry rasp for accented notes. |
| `soft-spire` | An 840 Hz lowpass smooths the saw and a 160 ms attack takes the edge off the onset. Use it for a slow, connected line. |
| `pulse-thread` | A 7.2 Hz square LFO switches the filtered square between two amp levels without changing pitch. Leave a note held to let the tremolo mark time. |
| `dusk-whistle` | A separate falling envelope gives bandpassed noise a breathy onset under the sine. Use it for a quiet melody with room around the attack. |
| `bent-glint` | An envelope brings a filtered square up from five semitones below pitch in 128 ms and opens the filter at the same time. Use it where each note should scoop into place. |
| `echo-ribbon` | A triangle and quiet fifth feed a 375 ms delay with 45% feedback. Leave gaps after notes so the dotted-eighth repeats can answer the lead at 120 BPM. |

## Keys, plucks and pads

Contributed by Ricardo Felix in `688ead7`. See the [render review](keys-plucks-and-pads.md).

### Keys

| Patch | Articulation | Design and use |
| --- | --- | --- |
| `chalk-tine` | Short/dry | A separate fast envelope cuts off the high triangle tine over a sine body. Use for sharp chord attacks without a bright sustain. |
| `muted-prism` | Short/dry | A short filter envelope closes a tracked low-pass on a saw before the amp decays. Play syncopated chord stabs. |
| `dry-reed` | Short/dry | A band-pass brings out the square's upper harmonics; a rounded attack and short release separate close voicings. |
| `twin-chime` | Resonant/layered | A slightly sharp octave sine colors the root as both decay into a small room. Use for open voicings. |
| `hollow-board` | Resonant/layered | A resonant low-pass softens a square over a triangle sub; the initial knock recedes to a held body. Use for low chord accents. |
| `low-glass` | Resonant/layered | A low sine under a triangle fifth runs through mild drive and a longer release. Use for legato chord changes with weight. |
| `wavering-bell` | Moving/spatial | A sine LFO bends the high fifth more than the root, widening their interval in motion. Leave room around sparse chords. |
| `trailing-felt` | Moving/spatial | A low-passed triangle leaves a quarter-second echo after its short body. Use for broken chords with deliberate gaps. |
| `breathing-keys` | Moving/spatial | A triangle LFO sweeps noise and a triangle through a resonant filter into a damp room. Use for sustained chords that still speak promptly. |

### Plucks

| Patch | Articulation | Design and use |
| --- | --- | --- |
| `pin-drop` | Short/dry | A fast upper sine pulse rings over a slightly longer root sine. Use to mark a beat without filling the gap after it. |
| `clipped-string` | Short/dry | A saw starts bright, then a tracked low-pass closes before the amp reaches zero. Play picked eighth notes. |
| `cork-tick` | Short/dry | A band-pass blends a triangle and a burst of noise. Use for short tuned percussion. |
| `paired-wire` | Resonant/layered | A flat triangle and sharp saw beat as their shared envelope decays. Use for double-course-style arpeggios. |
| `amber-tooth` | Resonant/layered | A low sine supports a filtered saw; drive roughens the long initial decay. Use for plucked low-mid counterlines. |
| `hollow-pin` | Resonant/layered | A resonant band-pass brings a square and a sine fifth together; both decay to zero. Use for woody, pitched accents. |
| `skipping-thread` | Moving/spatial | A triangle and upper sine fifth drop out quickly, leaving closely spaced delay taps. Use for sparse, offbeat figures. |
| `drifting-pick` | Moving/spatial | An envelope pulls two partials down by different intervals into a brief unbent decay. Use for falling accents. |
| `fading-spark` | Moving/spatial | A high-pass sends the saw's edge and a touch of noise into a large reverb. Use for bright pickups with room to ring. |

### Pads

| Patch | Articulation | Design and use |
| --- | --- | --- |
| `veiled-sine` | Quick/dry | A sine and a soft octave triangle rise promptly and sustain without effects. Use under busy melodies. |
| `muted-bank` | Quick/dry | A tracked low-pass keeps a saw subdued while preserving its harmonics up the keyboard. Use for held chords with a defined onset. |
| `quiet-reed` | Quick/dry | A tracked band-pass leaves a narrow slice of the square's harmonics. Use as a dry, steady inner voice. |
| `split-horizon` | Resonant/layered | A low triangle arrives before a separately enveloped upper fifth; a small reverb ties them together. Use for voicings that unfold from low to high. |
| `velvet-stack` | Resonant/layered | Oppositely detuned saws beat around a stable triangle, all under the same low-pass. Use for wide, sustained triads without a long effect tail. |
| `hollow-cloud` | Resonant/layered | A band-pass picks out the middle of a square and a triangle fourth before they enter a room reverb. Use for suspended voicings with little bass. |
| `slow-orbit` | Moving/spatial | A slow sine LFO changes amp gain and gently bends the upper fifth in a damp room. Use for long chords with a slow pulse. |
| `shifting-mist` | Moving/spatial | A triangle LFO changes the cutoff on the saw and noise together. Use for sustained notes whose grain comes and goes. |
| `trailing-glow` | Moving/spatial | A slightly flat upper sine lights a triangle swell; delay feeds a room reverb. Leave space after chord changes for the old harmony to clear. |

## Drums

Contributed by Ricardo Felix in `edf11ca`. Each patch is a single pitched voice, not a kit.
The MIDI pitches are preview defaults, not pad assignments. See the [render review](drum-sounds.md).

| Patch | Family | Preview MIDI | Design and use |
| --- | --- | --- | --- |
| `sinking-hide` | Kick | 36 | A 26-semitone envelope bends a sine into a rounded low tail. Leave space around it in a sparse kick pattern. |
| `blunt-foot` | Kick | 36 | A quickly falling triangle runs through a low-pass and drive. Its short, rough thump fits under busier bass parts. |
| `ticking-root` | Kick | 36 | A brief high-passed noise tick sits over a falling sine tuned below the note. Use where the kick's timing needs to cut through. |
| `grain-snap` | Snare | 38 | High-passed noise carries the crack; a triangle body drops out well before the noise. Use for a sharp backbeat. |
| `taut-shell` | Snare | 38 | Two inharmonic sines ring longer than the band-passed noise above them. Use for a backbeat with a pitched body. |
| `brushed-rim` | Snare | 38 | A brief triangle marks the stroke before a slower band-passed noise envelope opens and decays. Use for soft ghost notes. |
| `tight-fizz` | Hat | 42 | A high-pass leaves the bright edge of a tightly gated noise burst. Use for closed sixteenths. |
| `tilted-spray` | Hat | 42 | A falling envelope pulls the cutoff of a resonant band-pass down through noise. Use for offbeat hat accents that darken as they decay. |
| `hanging-silk` | Hat | 42 | High-passed noise and a soft square edge continue under a longer release. Use as the open hit in a closed-hat pattern. |
| `deep-clay` | Tom | 45 | A low sine and its octave triangle fall by different intervals under a broad amp envelope. Use for the low note of a fill. |
| `twin-skin` | Tom | 45 | Two falling sine partials have separate decays; the higher mode drops away first. Use for a ringing mid-tom accent. |
| `dry-cup` | Tom | 45 | A short triangle bend and a little noise strike a pitch-tracked band-pass. Use for quick, hollow fill notes. |
| `wood-fleck` | Percussion | 60 | A triangle knock outlasts a higher sine tick, both cut short. Use for a syncopated woodblock-like accent. |
| `sand-stitch` | Percussion | 60 | A fast triangle LFO moves a noise band under a slightly softened attack. Use as a shaker between stronger hits. |
| `bright-rivet` | Percussion | 60 | Two offset sines ring out past a fast high triangle strike. Use for a metallic punctuation that leaves room for the next beat. |
