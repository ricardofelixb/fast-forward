# e06s09: Peak marks on the master meter and the mixer strips

## 1. Story

As someone mixing, I can see the same channel levels and falling peaks whether I look at the headers, the master meter or the mixer.

## 2. Type, risk, context

Feature, P3, 2 BCPs. Depends on e06s07 for the status line's master slot, e06s08 for the shared frame and peak decay, and e05s07 for the mixer's mouse controls. e05s06's master and strip meters are the baseline.

Accepted limits: the over mark is a live indication, not a latched clip counter. It reflects the measured sample peaks, including the master after limiting, not true peak or pre-limiter clipping. The screenshot shows the resting meter; tests exercise active levels.

## 3. Context and dependents

`crates/ff-ui/src/mixer_view/meter.rs::StereoMeter` draws a horizontal master or vertical strip by splitting the meter into two bands. `crates/ff-ui/src/transport_bar.rs` uses it for the master; `crates/ff-ui/src/mixer_view.rs` uses it for tracks, returns and the mixer master, and formats the existing numeric peak label. e06s08 adds shared falling-peak state for each metered strip and master. Reuse it, do not add a second read or clock.

- `shell` locates `Master meter`, `mixer_view` exercises the visible limiter row, and `mixer_mouse` hits the controls by row labels. Keep the meter roles, readout formats, sizes and mouse rectangles. `status_line` guards the master slot position.
- `track_header` and `meters_view` verify that the same reading and decay rules still drive the headers. No bank or IPC change.

Files: `crates/ff-ui/src/{transport_bar.rs,mixer_view.rs,mixer_view/meter.rs,track_list.rs}` as needed to share painting; `crates/ff-ui/tests/meters_master.rs` (new), `tools/shot/master.scene` (new), `README.md`. No new packages.

## 5. Requirements

#### MODIFIED: Master and strip meters

**Before:** two live bands, no falling marker or over mark. **After:** draw each band's e06s08 peak as a 1 px line in `foreground`, in the meter's orientation, scaled to the same -60 to 0 dBFS range as its fill. Draw a 2 px red mark at the band's full-scale end when its sampled peak exceeds 1.0 linear, including in headers. Give the over mark priority when it covers the peak line. At 1.0 linear there is no over mark. On the next reading at or below 1.0 it goes out, even if the falling mark is still at full scale. No marker beyond the well. Do not change existing fill colours, meter geometry, limiter text or numeric strip readout.

Use one paint path for the orientation and marks; the reason to share it is that the same sampled channel should indicate the same over and decay in all three locations. Keep repaint scheduling in e06s08's single frame update.

## 17. Acceptance

`meters_master` feeds distinct left and right values, tests horizontal and vertical mark positions and verifies red above full scale on just the over channel. A later reading clears red but retains the falling mark until its floor. The master in the top bar and the mixer have identical levels and marks after normalizing the geometry. Hiding and reopening the drawer does not restart decay. Run `mixer_view`, `mixer_mouse`, `status_line` and `meters_view` regressions.

`master.scene`: add two tracks and a return, open mixer with `key x`. Check for `selection`, `dark_background` and both track colours in the dark and light themes. Look at both screenshots for the top master meter and orderly meter wells on tracks, the return and mixer master, without displaced controls.

### Verification Script

```bash
set -euo pipefail
cargo test -p ff-ui --locked --test meters_master --test mixer_view --test mixer_mouse --test status_line --test meters_view
bash tools/shot.sh master
```
