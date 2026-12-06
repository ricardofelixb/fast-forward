# Optional operator check after implementation

Not run. Fake devices, scene captures and allocation tests are software evidence only. Do not automate this checklist or run it on the user's behalf.

1. With permission, connect an interface with two distinguishable inputs. Start `ff serve` on a scratch project. Open Ctrl+, and compare with `ff input status --json`: Off. Note OS, host, interface and reported configuration. Do not save samples or publish local device IDs.
2. Select that interface explicitly. Assign channel 2 to a track. Send signal to channel 1 only, then channel 2 only. Compare Settings and CLI track readings; the track should respond only to channel 2. Check while transport is stopped. No signal should enter playback or create a clip.
3. Unplug during signal. Check lost state and cleared levels in both clients; change system default, then reconnect. Neither action should resume capture. Select the route again to restart.
4. Select Off, save and restart. Verify channel 2 survived and device selection did not. Record observed results separately from expected results, including skips, errors and backend. No hardware result is required for CI.
