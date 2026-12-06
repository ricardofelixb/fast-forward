# e12s05: Control hum input in the window

## Requirements
ADDED: Put a labeled Hum to MIDI control beside e11's Settings input route. Show Off, Listening or Lost with reason, armed track/channel and detected note or silence. Explain that live keyboard input pauses while listening. Disable enable-action on unavailable routes with the corrective step visible. Keep disable reachable while listening. Route changes still belong to e11. Use s04's typed commands and status; no local copy of the enabled flag or second subscription.

Impact fast-forward-448225: Settings and UI watch observe session state; only the engine may call the live keyboard/record path. UI refresh and external CLI toggles must never submit note events. Missing coverage: polling/closing Settings during a take or route loss, and CLI/GUI agreement without opening an input.

Accepted limits: Settings control, no always-on tuner, calibration or new shortcut.

## 17. Acceptance
Use headless UI interactions with fake status and command capture. Navigate by keyboard and mouse; assert one request per toggle, immediate external-state refresh on next poll, no request on open/repaint/close, and no enabled-looking control after loss. Check live status is read-only during recording. Extend the shot scenes with `hum.scene` showing the control in no-device mode; run `bash tools/shot.sh hum` and inspect target/shots/hum-dark.png and target/shots/hum-light.png for readable labels, reason and focus without overlap. No screenshot job enables a mic.
