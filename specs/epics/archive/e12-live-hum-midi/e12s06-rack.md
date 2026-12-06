# e12s06: Record kit receive pitches, not pad play pitches

## Requirements
ADDED: Prove hum input uses e09s04 live rack dispatch unchanged. After s03 and e09s04 land, use a small real project kit with receive 36 and 38 mapped to distinct pad sounds and different play pitches. No factory content dependency, drum classifier, remapping table or plugin. Exercise each receive pitch by generating its fundamental, not by injecting MIDI in place of the detector.

Impact fast-forward-448225: live mixer.keyboard dispatch, pitch-keyed Capture::note, schedule/preview/adopt and piano roll all depend on receive identity. e09s04 already routes the armed keyboard; absent coverage is hum-derived mapped and unmapped edges across record, wrap and commit. Use a keyboard performance as the reference, not a second kit renderer.

Accepted limits: unmapped pitches record normally but the kit makes no sound. This is acceptance of rack routing, not a promise that unpitched drum syllables produce hits.

## 17. Acceptance
In a device-free engine feed 36, 38 and unmapped 40 with rests. Compare per-pad rendered samples and onset counts with the reference, including silence for 40 with tails cleared. Assert recorded piano-roll pitches [36,38,40], not play pitches, all velocity 100, and compare replay at the stored beats against the reference. Loop and commit without a duplicate onset, undo one pass, then disarm while held with no hanging pad. Do not compensate for failure by adding a separate hum kit path.
