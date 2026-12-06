# Ableton Live arrangement automation: what e07 matches, simplifies and defers

Source: the official Live 12 manual, read on 2026-12-06. Nothing here comes from the application binary.

- [A] "Automation and Editing Envelopes": https://www.ableton.com/en/live-manual/12/automation-and-editing-envelopes/
- [C] "Clip Envelopes": https://www.ableton.com/en/live-manual/12/clip-envelopes/

Section names below are the manual's own headings. The only anchor checked is
`[A]#drawing-and-editing-automation`; the other sections are cited by heading.

## What Live does

| # | Behaviour in Live | Where |
|---|---|---|
| 1 | Automation is "the movement of a control across the song timeline". An automation envelope defines "the absolute value of a control at any given point in time"; a clip modulation envelope "can only influence this defined value". | [A] intro; [C] "Mixer and Device Clip Envelopes" |
| 2 | "In the Arrangement, clips only have modulation envelopes, while the automation envelopes reside on the track's automation lane." A fade over eight repeats of a one-bar loop needs an envelope that is not tied to the clip's loop. | [C] "Mixer and Device Clip Envelopes", "Programming a Fade-Out for a Live Set" |
| 3 | Automation Mode is toggled by a button above the track headers or the `A` key. | [A] "Drawing and Editing Automation", item 1 |
| 4 | "Envelopes appear in the track's main automation lane, 'on top of' the audio waveform or MIDI display." Vertical axis is the control value, horizontal is time. | same, item 3 |
| 5 | A Device chooser and an Automation Control chooser pick which control's envelope is shown; LEDs mark the automated ones. Clicking a control also shows its envelope. | same, items 2, 4, 5 |
| 6 | `+` moves an envelope to its own lane below the clip, `−` hides it ("hiding a lane from view does not deactivate its envelope"), and a toggle folds the extra lanes. | same, items 6–8 |
| 7 | Draw Mode off: "Click at a position on a line segment to create a new breakpoint there." "Double-click anywhere in the envelope display that is not on a line segment, to create a new breakpoint there." "Click on a breakpoint to delete it." | [A] "Editing Breakpoints" |
| 8 | "Click and drag a breakpoint to move it." Values are shown when creating, hovering over or dragging a breakpoint. | same |
| 9 | Right-click a breakpoint, "Edit Value", to type an exact value. | same |
| 10 | Breakpoints snap to nearby grid lines; Alt (Win) / Cmd (Mac) while dragging horizontally bypasses the snap. Shift while dragging vertically is a finer resolution. | same |
| 11 | Dragging a breakpoint over a neighbour removes the neighbour. | same |
| 12 | Alt/Option-drag on a segment curves it. | same |
| 13 | Draw Mode (`B`) draws steps as wide as the grid. | [A] "Drawing Envelopes" |
| 14 | Time-selection tools: stretch and skew handles, Simplify Envelope, automation shapes, cut/copy/paste/duplicate of envelope selections, also between parameters. | [A] "Stretching and Skewing Envelopes", "Simplifying Envelopes", "Inserting Automation Shapes", "Edit Menu Commands" |
| 15 | Recording control moves as automation with Automation Arm while Arrangement Record is on. | [A] "Recording Automation in Arrangement View" |
| 16 | Changing an automated control while not recording overrides its automation (the LED goes off) until Re-Enable Automation is pressed, for all controls or one. | [A] "Overriding Automation" |
| 17 | Delete Automation (context menu or Ctrl+Backspace / Cmd+Delete): "the control's value stays constant across the entire Arrangement timeline". | [A] "Deleting Automation" |
| 18 | An automated control shows a small LED. | [A] "Recording Automation in Arrangement View" |
| 19 | "When moving Arrangement View clips, Live normally moves all automation with the clip"; Lock Envelopes locks envelopes "to the song position rather than to the clips". | [A] "Locking Envelopes" |
| 20 | "Practically all mixer and device controls in Live can be automated, including the song tempo." Switches have a discrete value axis. | [A] intro, "Drawing and Editing Automation" item 3, "Editing the Tempo Automation" |

The manual does not state what an envelope's value is before its first or after its last breakpoint, how a
value is interpolated between two breakpoints for a frequency control, or what happens at a seek. Those are
Fast Forward decisions in `scope.yaml`, not claims about Live.

## What e07 does with each

| # | e07 | Kind | Story |
|---|---|---|---|
| 1 | A lane holds the absolute value of one control of one track at song beats. No modulation envelopes. | Match (automation), defer (modulation) | s01 |
| 2 | Lanes belong to the track and are addressed in song beats, so one fade spans every repeat of a clip. Clips hold no envelopes. | Match | s01, s02 |
| 3 | Automation mode is toggled with `E` in the timeline, because `A` already adds a track. | Match, other key | s07 |
| 4 | The envelope is drawn over the clips in the track's row; clips are dimmed while the mode is on. | Match | s07 |
| 5 | One chooser, cycled with `V`, over the track's targets (volume, then each filter cutoff). No click-a-control shortcut. | Simplify | s07 |
| 6 | No extra lanes under the track: one envelope per track is visible at a time. Leaving the mode hides envelopes and they keep playing. | Simplify (lanes), match (hidden envelopes stay active) | s07 |
| 7 | Click on the line adds a breakpoint there; double-click off the line adds one at the pointer. A plain click on a breakpoint selects it and right-click removes it, as right-click already removes a clip. | Match (add), adapt (remove) | s09 |
| 8 | Drag moves a breakpoint; the value under the cursor or pointer is shown in a readout in the track's row. | Match | s08, s09 |
| 9 | `G` opens the prompt with the breakpoint's command, to type an exact value. | Match, by key | s08 |
| 10 | Breakpoints snap to bars; Alt snaps to beats, as Alt already does for clips. Shift is the fine step for values. | Match (Shift), adapt (Alt is finer, not free) | s08, s09 |
| 11 | A breakpoint stops one tick short of its neighbour and never removes it. | Simplify | s08, s09 |
| 12 | Straight segments only. | Defer | none |
| 13 | No Draw Mode. A step is two breakpoints one tick apart. | Defer | none |
| 14 | None of the time-selection tools. `automation clear --from --to` removes a range. | Defer | s01 |
| 15 | No automation recording. | Defer | none |
| 16 | Override is explicit: `ff automation enable t1 volume off` (key `U`) switches a lane off and the base value plays; `on` is Re-Enable. Changing the base value never switches a lane off. | Simplify | s04, s08 |
| 17 | `ff automation clear t1 volume` (key Ctrl+Backspace) removes the lane and the base value plays everywhere. | Match | s01, s08 |
| 18 | The track header's volume is drawn in red while its volume lane is on. | Match (mixer volume), simplify (patch controls show no mark outside the mode) | s07 |
| 19 | Lanes always stay at their song position; moving a clip never moves breakpoints (Live with Lock Envelopes on). | Simplify | s01 |
| 20 | Targets are track volume and the cutoff of a filter block in the track's patch. Pan, sends, other block parameters, returns, master and tempo are later targets. | Simplify | s01, s05 |

## Audible results to expect

- A volume lane from 0 dB at beat 0 to −60 dB at beat 32 over a one-bar clip repeated eight times: each repeat
  is quieter than the one before, by 7.5 dB per bar.
- A cutoff lane from 200 Hz to 8000 Hz over the same span: each repeat is brighter (`centroid_hz` rises), on
  that track only. Another track that uses the same patch keeps the patch's cutoff.
- With the lane switched off, or cleared, every repeat sounds the same again.
