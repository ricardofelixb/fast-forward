# Factory sound provenance

These sounds use Fast Forward's stock synthesis and effects blocks. None needs samples or external presets. The commits below identify where the graphs entered the repository.

| Patch | Introduced in | Graph |
| --- | --- | --- |
| `init` | `61f0e31` | Saw through a wide-open filter and a short amp envelope. |
| `pad` | `522a891` | Filtered triangle with a slow attack and reverb. |
| `sub-bass` | `522a891` | Sine tuned an octave down with a held amp envelope. |
| `pluck` | `522a891` | Triangle with a fast attack and almost no sustain. |
| `lead` | `522a891` | Square tuned an octave up, then driven. |
| `keys` | `522a891` | Sine and octave triangle with a falling envelope and light delay. |
| `bass` | `c5e02a1` | Saw through a resonant lowpass and drive, with a short decay. |
| `kick` | `9afd801` | Sine with a falling pitch envelope. |
| `snare` | `9afd801` | Filtered noise and a short pitched body. |
| `clap` | `9afd801` | Filtered noise with a short delay. |
| `rim` | `9afd801` | A short, bandpassed strike. |
| `closed-hat` | `9afd801` | A short burst of filtered noise. |
| `open-hat` | `9afd801` | Filtered noise with a longer decay. |
| `tom` | `9afd801` | Triangle with a falling pitch envelope. |

The `drums` kit was introduced in `9afd801` with these same eight pads. Its two tom pads play the same graph at different pitches. See [the drum map](drum-sounds.md).
