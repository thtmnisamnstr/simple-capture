# Manual test checklist

The steps only a person can do: real clicks and key presses, region drags, system picker picks,
plugging and unplugging hardware, sleep and wake, and the release bundle, which agents never
launch. Everything else is covered by automated tests (`just test`, `just e2e`, `just app-driver`,
`just sync-test`, `just soak N`, `just killtest`; docs/M1_PLAN.md §6).

Every step has an ID, what to do (**Do**), the result that counts as a pass (**Expect**) and where
to check it (**Look**). Write the outcome in the results log (§11) and every Screen Recording,
Camera or Microphone prompt you see in the prompt log (§12).

Sections 1–10 cover macOS (M1). Windows and Linux are in §13.

---

## 0. Before you start

### 0.1 Setup (once)

```bash
cd ~/Documents/Development/simple-capture      # the main checkout, on the branch under test
just setup                                      # toolchain, ui/node_modules
just helpers                                    # FFmpeg/ffprobe helpers (once; needed for export)
cargo build --locked -p simple-capture-cli -p sc-devtools
```

- Everything with a permission (the app, CLI recordings) runs as a child of
  `~/Applications/Simple Capture Dev.app` through `tools/macos-dev-host/run.sh`; `just run` does
  this for you. The dev host already holds the Screen Recording, Camera and Microphone grants.
  **Expected: no permission prompt anywhere in §1–§9.** If one appears, write it in §12.
- `just run` takes the live lock. If an agent's live run holds it, the terminal waits (up to
  30 min) and prints `==== LIVE RUN START ...` when the lock is yours. While an agent's live run
  banner is up, stay off the screen.
- `just run` keeps the Mac awake (`caffeinate`) while the app runs; an explicit Sleep still works.
- Stop the app with tray → **Quit**. Ctrl-C in the `just run` terminal also quits gracefully.
- To try the real app (`com.simplecapture.desktop`, its own grants) build it with
  `scripts/local-bundle.sh` (release build in `target/skia/release/bundle/macos/`). It is the
  sandboxed app the DMG and the Mac App Store ship (ADR-058). It is signed with the Developer ID
  when the keychain has one, else with the self-signed "Simple Capture Local Signing"
  certificate, so Screen Recording, Camera and Microphone stay granted across rebuilds; without
  either the bundle is ad hoc signed and every rebuild needs the grants again. Being sandboxed,
  it keeps its settings and logs in
  `~/Library/Containers/com.simplecapture.desktop/Data/Library/Application Support/com.simplecapture.desktop/`
  instead of the paths below.

### 0.2 Where to look

| What | Where |
|---|---|
| Projects | `~/Movies/simple-capture/<YYYY-MM-DD HH.MM.SS> <title>.sc/` (a plain folder) |
| Inside a project | `project.json` (state, segments, tracks, health), `journal.jsonl` (one event per line), `session.log`, `tracks/screen-000.mov`, `screen-001.mov`, … one per segment, `tracks/camera.mov`, `tracks/mic.mov`, `tracks/system_audio.mov` |
| Exports | next to the project folder: `<project name without .sc>.mp4` (then ` 2.mp4`, …) |
| App log | the `just run` terminal, and `~/Library/Application Support/com.simplecapture.desktop/logs/simple-capture-app.log` |
| Settings, probe cache | `~/Library/Application Support/com.simplecapture.desktop/` (`settings.json`, `probe-v1.json`) |

`SC_PROJECTS_DIR=/some/folder just run` records somewhere else (used in §7.4).

### 0.3 Shell helpers

Paste once into the terminal you use for checks (not the one running `just run`):

```bash
cd ~/Documents/Development/simple-capture
FFPROBE="$PWD/third_party/out/macos-arm64/ffprobe"
SC="$PWD/target/debug/simple-capture"
sclast() { ls -dt "${SC_PROJECTS_DIR:-$HOME/Movies/simple-capture}"/*.sc | head -1; }
scsize() { "$FFPROBE" -v error -select_streams v:0 -show_entries stream=width,height,r_frame_rate:format=duration -of compact=p=0 "$1"; }
scshow() {
  local d="${1:-$(sclast)}"
  python3 - "$d" <<'EOF'
import json, os, sys
d = sys.argv[1]
p = json.load(open(os.path.join(d, "project.json")))
r = p["recording"]
print("project:", os.path.basename(d.rstrip("/")))
print("state:  ", p["state"], "   canvas:", json.dumps(p["output"].get("canvas", {}).get("aspect")))
for s in r["screen"]["segments"]:
    end = s.get("end_rec_ns")
    print(f'  {s["id"]:<4} {s["start_rec_ns"]/1e9:7.2f} -> {"open" if end is None else f"{end/1e9:7.2f}"} s'
          f'  {s["frame_px"]["w"]}x{s["frame_px"]["h"]}  via={s["via"]}  end={s.get("end_reason")}'
          f'  source={json.dumps(s["source"])[:70]}')
for t in r["tracks"]:
    h = t["health"]
    dur = t.get("duration_ns")
    print(f'  {t["id"]:<13} {t["file"]:<24} {"?" if dur is None else f"{dur/1e9:.2f}"} s'
          f'  frames={h["frames"]} dropped={h["dropped"]} gaps={len(h["gaps"])}')
EOF
  echo "  journal (last 4):"; tail -n 4 "$d/journal.jsonl" | sed 's/^/    /'
}
```

`scshow` prints the newest project (or the one you pass): its state, every segment (times,
pixel size, `via`, end reason, source) and every track (duration, frames, dropped, gaps).

**A good recording, in general:** `state: finalized`; segments tile the timeline (each one starts
where the previous one ended, the last one ends at the stop); `dropped` is 0 or close to it; the
audio tracks run the whole recording; the journal ends with `{"ev":"stop",…,"reason":"user"}` (or
the reason the step names). QuickTime plays every `tracks/*.mov`.

### 0.4 Checking a recording for our own pixels

Several steps ask you to check that our UI is **not** in the recording. Open the segment file
(`open "$(sclast)/tracks/screen-000.mov"`, QuickTime) or the export and step through it with the
arrow keys at the moments our windows were on screen. Expect: where the floating bar, recorder
panel, switch popover, overlays or tray menu were, the recording shows whatever was behind them;
in the menu bar there is a gap where our status item sits. Any of our pixels in any frame is a
fail (note the frame time and which window).

---

## 1. Launch and onboarding

**L1. `just run`**
- Do: `just run` in a terminal.
- Expect: the build finishes, the live banner prints, our icon appears in the menu bar. No Dock
  icon, no focus change: the app you were using stays frontmost. No permission prompt.
- Look: menu bar, Dock, the terminal (`starting` log line with `permission_host:
  Some("com.simplecapture.dev")`).

**L2. Tray menu**
- Do: click the menu-bar icon.
- Expect: Open Recorder · Start Recording · Switch Source… · Quit.
- Look: the menu.

**L3. Recorder panel**
- Do: tray → Open Recorder.
- Expect: the "simple-capture" panel with grouped sections Source (Displays / Windows / Apps),
  Frame, Camera, Audio and Video, and a footer with the chosen source and a red Record button. No
  "Permissions needed" banner (all three grants held). If a recording from an earlier crash exists,
  a yellow "A recording from a previous session was recovered." line with Show in Finder. The
  controls look and behave like macOS ones in light and dark mode (System Settings → Appearance).
- Look: the panel.

**L4. Onboarding window**
- Do: if the panel shows "Permissions needed" (the dev host lacks one grant), click it. If all
  three grants are held the banner is hidden; then this step is covered by B1 and B5 in the release
  bundle. Do not change grants to test it.
- Expect (whenever it shows): three rows, Screen Recording, Camera, Microphone, each with a status
  badge (Granted / Denied / Not asked yet / Restricted / Unknown) read **without prompting**;
  Continue only on "Not asked yet"; Open Settings… on anything not granted; the "Why macOS may ask
  again" disclosure explains builds from source and the macOS 15 reminder / private-picker bypass
  alert, and points to the System Picker.
- Look: the onboarding window; §12 for any prompt.

---

## 2. Sources (own chooser)

For each step: choose the source, press **Record**, record about 10 s while moving a window or
scrolling something inside the source, stop with the bar's **Stop**, then `scshow`.

**S1. Main display**
- Do: Displays tab → the "(main)" display → Record.
- Expect: the floating bar appears (timer counting, Switch, Stop, ✕); the tray title shows the
  elapsed time (`0:07`); Stop opens the "Recording saved" window (Duration, Size, Project, Export
  MP4, Show in Finder). One segment, `frame_px` = the display's pixel size shown in the list.
- Look: bar, menu bar title, Saved window, `scshow`, `screen-000.mov` in QuickTime.

**S2. Window**
- Do: Windows tab → a window of another app (e.g. a Finder window) → Record; move and resize the
  window, put another window on top of it for a second.
- Expect: the recording shows only that window, following it when moved; the covering window
  does not appear. `source.kind = window`.
- Look: QuickTime, `scshow`.

**S3. Application**
- Do: Apps tab → an app with two windows (e.g. Finder) → Record; open a third window of that app
  during the recording; also show a window of a different app on top.
- Expect: all windows of that app on the chosen display appear, including the one opened
  mid-recording; other apps' windows do not. Frame = that display.
- Look: QuickTime, `scshow` (`source.kind = application`).

**S4. Region (drag)**
- Do: Region… → the region overlay covers the display with "Drag to select a region ·
  Esc to cancel". Drag a rectangle; move it by dragging inside; resize from a corner and an edge
  handle; type W and H in the toolbar; try the shape presets (Free, 16:9, 9:16, 4:3, 1:1; Match
  frame is disabled while the frame is Original); Esc once to cancel, then again with Use region.
  Record.
- Expect: the toolbar shows `pt · W×H px`; Esc closes the overlay with nothing chosen; Use region
  sets "Source: region…" in the panel. The recording shows exactly the dragged rectangle;
  `frame_px` equals the px figure shown in the toolbar (rounded to even numbers).
- Look: overlay, panel Source line, `scshow`, `scsize "$(sclast)/tracks/screen-000.mov"`.

**S5. Odd-sized region**
- Do: a region with odd point sizes (e.g. W 333 × H 211) on a Retina display; Record 5 s.
- Expect: records; `frame_px` even (e.g. 666×422); QuickTime plays it without a green or black
  edge.
- Look: `scshow`, QuickTime.

**S6. Pick mode (click)**
- Do: Click a Window. A dimmed overlay with a card "Record… / Click a window / D whole
  display / Drag for a region / P system picker / Esc cancel". Hover over windows (each is
  highlighted with its title), click one.
- Expect: the panel Source line shows that window. Repeat with **D** (whole display), with a drag
  (region), and with **Esc** (nothing changes). Record once from a pick.
- Look: overlay, panel, `scshow`.

**S7. Second display at a different scale** (needs an external display whose scale differs from
the built-in one, e.g. a 1× monitor next to a 2× Retina screen; a Sidecar iPad also works)
- Do: (a) record the non-main display; (b) Region… with the cursor on the second display
  and drag a region there; (c) Click a Window, move the cursor from one display to the
  other, click a window on the second display; (d) Apps tab: "Record on" the second display.
- Expect: (a) `frame_px` = the second display's pixel size; (b) the overlay opens on the display
  under the cursor; px = pt × that display's scale; the recording shows the right area of the
  right display (region coordinates are display-local); (c) the pick overlay follows the cursor
  to the other display; (d) only that app's windows on that display.
- Look: `scshow` (`display_id`, `scale`, `region_pt`), QuickTime.

**S8. Frame and small-content warning**
- Do: choose a small window or region, then Frame 9:16 (or a shape far from the source's).
- Expect: the warning "The source will look small in this frame…" appears; the preview shows the
  source inside the frame with the background around it; "Video size W×H" updates per shape.
- Look: panel Frame section.

**S9. Camera, mic, system audio**
- Do: choose a camera, a microphone, System audio All; Record 15 s while talking and playing a
  video or music; stop.
- Expect: "Recorded now, shown in M2." under Camera; `tracks/camera.mov`, `mic.mov` and
  `system_audio.mov` exist, each about as long as the recording, no gaps; QuickTime plays camera
  video, your voice in mic.mov, the music in system_audio.mov. The camera is not in the export
  (M2).
- Look: `scshow`, QuickTime on each track file.

**S10. System audio App**
- Do: Apps tab → an app playing sound (e.g. Music); System audio App; meanwhile play a different
  sound from another app (e.g. a YouTube tab in Safari while recording Music). Record 10 s.
- Expect: App is only enabled when the source is an app ("Choose an app as the source to record
  only its audio" otherwise); `system_audio.mov` has only the chosen app's sound.
- Look: panel, QuickTime on `system_audio.mov`.

**S11. Mic Mode**
- Do: choose a microphone, click the ⋯ button next to it (Mic Mode; also once during a recording).
- Expect: macOS's own Mic Mode panel (Control Center) opens; the button is hidden with no mic.
  If macOS shows nothing while the mic is idle, note whether it works during a recording.
- Look: the Control Center panel; note the macOS version in §11.

**S12. Cursor and click highlight**
- Do: record 5 s with Show the cursor off, then 5 s on with Highlight clicks on, clicking a few
  times.
- Expect: off: no cursor in the video; on: cursor visible. Highlight clicks shows on macOS 15+
  only (hidden on macOS 14) and draws the system's click circles.
- Look: QuickTime.

**S13. 60 fps gating**
- Do: Frame rate: try 30, 60 and 60 at 1× on each display; then plug in a display
  that was not connected at launch and select it.
- Expect: 60 fps options are enabled only when the launch probe passed for that display; a
  disabled option says why ("This Mac can't keep up…" or, for a display connected after launch,
  "Not measured for this source's display yet" until the next launch). With 60 fps a 10 s
  recording has about 600 frames (`frames` in `scshow`) and no "Frames are dropping" notice;
  `r_frame_rate` in `scsize` is about 60.
- Look: panel Video section, `probe-v1.json`, `scshow`, `scsize`.

---

## 3. Switching while recording

Start each recording on the main display, switch at least twice, stop, then `scshow`. Every switch
adds a segment whose start equals the previous segment's end; audio and camera tracks run the
whole recording without gaps.

**W1. From the bar**
- Do: bar → Switch → the switch popover (Recent, Displays, Windows, search box, Region…,
  Click a Window, System… (System Picker)). Type part of a window title, choose it. Then Switch → a
  display.
- Expect: the bar says "Switching…" briefly, then "Recording"; the popover closes; Esc closes the
  popover without switching. Segments: display → window → display, `end=user_switch`.
- Look: bar, `scshow`, QuickTime per segment.

**W2. From the tray**
- Do: tray → Switch Source… (the popover opens below the icon) → a window; tray → Stop
  Recording.
- Expect: as W1; the tray item reads "Stop Recording" while recording and "Start Recording" after.
- Look: tray, `scshow`.

**W3. ⌥⇧S key press**
- Do: during a recording, put the cursor on a display and press ⌥⇧S (from any app); click a
  window. Again ⌥⇧S → D. Again ⌥⇧S → drag a region. Again ⌥⇧S → Esc. Also press ⌥⇧S when not
  recording.
- Expect: the pick overlay opens on the display under the cursor with "Switch to…"; each pick
  switches; Esc keeps the current source. Not recording: the overlay says "Record…" and the pick
  sets the panel's source. No Accessibility or Input Monitoring prompt. If another app owns ⌥⇧S,
  a notice "⌥⇧S is unavailable: …" appears on the bar instead.
- Look: overlay, bar, `scshow`, §12.

**W4. Switch to a region and between displays of different scales**
- Do: (needs S7's second display) switch main display → region on the second display → second
  display → window on the main display.
- Expect: one segment per source with its own `frame_px`; the export (§5) shows each segment
  contain-fitted in the frame.
- Look: `scshow`, export in QuickTime.

**W5. Closed window → "Switch source · Stop"**
- Do: record a window (TextEdit document works well), close that window (⌘W) mid-recording.
  Then choose **Switch source** on the bar and pick a display. Repeat, this time choosing
  **Stop**.
- Expect: the bar shows "Source closed — Switch source · Stop"; the video holds the last frame
  until you choose. Switch source continues in a new segment; Stop finalizes. The closed segment
  has `end=source_lost`; the journal has a `source_lost` event.
- Look: bar, `scshow`, `grep source_lost "$(sclast)/journal.jsonl"`.

**W6. Discard**
- Do: during a recording press ✕ on the bar → "Discard this recording?" → Keep; then ✕ → Discard.
- Expect: Keep continues recording; Discard stops and removes the project folder; no Saved window.
- Look: bar, `ls ~/Movies/Simple\ Capture`.

---

## 4. System picker (under the dev host)

Panel → System… (System Picker) (or **P** in pick mode). macOS shows its own content-sharing picker.

**P1. Pick a display**
- Do: System… (System Picker) → choose a display → in the panel "Record the whole display, or a region of
  it?" → Whole Display → Record 10 s.
- Expect: Source line ends "(system picker)"; segment `via=system_picker`, `frame_px` = display
  pixels. Any prompt or "bypass the private window picker" alert goes in §12.
- Look: panel, `scshow`, §12.

**P2. Pick a window**
- Do: System… (System Picker) → a window → Record 10 s.
- Expect: as S2, `via=system_picker`.
- Look: `scshow`, QuickTime.

**P3. Pick an app**
- Do: System… (System Picker) → an app → Record 10 s.
- Expect: as S3 (that app's windows only), `via=system_picker`.
- Look: `scshow`, QuickTime.

**P4. Cancel**
- Do: System… (System Picker) → Cancel in the picker. Again from pick mode with **P** → Cancel.
- Expect: nothing changes, no error; the source stays as before.
- Look: panel.

**P5. Display then region**
- Do: System… (System Picker) → a display → Region… → drag a region on that display → Use region →
  Record 10 s.
- Expect: the region overlay opens on the picked display; the recording shows the region;
  `source.kind = region`, `via=system_picker`.
- Look: `scshow`, QuickTime.

**P6. Switch with the picker**
- Do: during a recording, bar → Switch → System… (System Picker) → a window; then Switch → System
  picker… → a display.
- Expect: two new segments with `via=system_picker`; no gap in audio.
- Look: `scshow`.

**P7. Picked display with the floating bar visible — our pixels**
- Do: System… (System Picker) → the display where the floating bar will show → Whole Display → Record
  15 s. During the recording open the switch popover and close it, and open the tray menu.
- Expect: the bar, the popover and the tray menu are **absent** from the recording
  (`excludedWindowIDs` on a picked display), per §0.4.
- Look: QuickTime frame by frame (§0.4).

---

## 5. Export

**E1. Quick export from the Saved window**
- Do: after a recording, Size "Full size (long side up to 3840)" → Export MP4; then 1080p; then
  start one more and press Cancel.
- Expect: a progress bar with % and about-N-s-left, then "Exported <name>.mp4" with Show in Finder; the
  MP4 sits next to the project folder. Cancel shows "Export cancelled." and leaves no `.part`
  file and no `ffmpeg` process.
- Look: Saved window; `ls "$(dirname "$(sclast)")"/*.part`; `pgrep -l ffmpeg`.

**E2. Every aspect × background, in QuickTime**

The 20 combinations are recorded and exported by a script (4 s each, main display, no audio),
then you check them by eye:

```bash
sips -s format png "/Library/User Pictures/Animals/Owl.heic" --out "$HOME/Movies/sc-bg.png" >/dev/null
OUT="$HOME/Movies/sc-manual-exports"; mkdir -p "$OUT"
scripts/lib/live.sh bash -c '
OUT="$HOME/Movies/sc-manual-exports"
for a in original 16:9 4:3 1:1 9:16; do
  for bg in "solid:#1E6FD9" "linear:135:#FF5F6D@0,#FFC371@1" "radial:0.5,0.5,0.8:#2B5876@0,#F3E7E9@1" "image:$HOME/Movies/sc-bg.png"; do
    t="$(echo "$a ${bg%%:*}" | tr : x)"
    p=$(tools/macos-dev-host/run.sh "$PWD/target/debug/simple-capture" record --source display:main --duration 4 \
          --aspect "$a" --background "$bg" --camera none --mic none --system-audio off \
          --projects-dir "$OUT" --title "$t" | tail -n 1)
    target/debug/simple-capture export "$p"
  done
done'
open "$OUT"
```

- Do: open each MP4 in QuickTime; Window → Show Movie Inspector (⌘I) for the size.
- Expect, every file: plays; original: no background visible, the size is the display's pixel
  size (long side capped at 3840); 16:9 / 4:3 / 1:1 / 9:16: the screen is contain-fitted
  (centred, not stretched, not cropped) with the background on the two free sides; solid = one
  flat colour; linear = a diagonal blend; radial = a centre-out blend; image = the owl photo
  covering the frame (cropped, not stretched). No black bars except where the background is
  black.
- Look: QuickTime and its inspector; `scsize FILE` for exact numbers.

**E3. Export of a multi-segment recording**
- Do: export W1's or W4's recording.
- Expect: every segment appears in turn, each contain-fitted on the same canvas (a window segment
  looks smaller with the background around it); audio continuous across the cuts.
- Look: QuickTime.

**E4. Our UI and the tray menu absent from recordings**
- Do: record the main display 20 s with Original; during it: open the recorder panel (tray →
  Open Recorder), open the switch popover, open the tray menu and hold it open 3 s, press ⌥⇧S and
  Esc, open Region… from the popover and Esc. Export.
- Expect: none of our windows, overlays or the tray menu are in any frame; the menu bar shows a
  gap where our status item is (§0.4). If the open tray menu does appear, write it down with the
  frame time: the docs then ask whether to accept that exception.
- Look: QuickTime frame by frame.

---

## 6. Hardware and system events

**H1. Device lists update on hot-plug**
- Do: with the panel open and not recording, plug in (or turn on) a USB/Bluetooth microphone or
  camera (AirPods out of the case; Continuity Camera iPhone nearby); then remove it.
- Expect: within a few seconds the Camera / Microphone menus gain and then lose the device
  without reopening the panel.
- Look: panel menus.

**H2. Unplug camera mid-recording**
- Do: record with an external camera (USB camera, or Continuity Camera: lock or move the iPhone
  away) plus a mic; after 10 s remove the camera; record 10 s more; stop.
- Expect: the bar shows "Camera "<name>" disconnected"; recording continues; `camera.mov` ends at
  the unplug time and plays; the screen and audio tracks run the whole recording; the journal has
  a `device` event with `"change":"lost"` (or `disconnected`).
- Look: bar, `scshow`, `grep '"ev":"device"' "$(sclast)/journal.jsonl"`.

**H3. Unplug mic mid-recording**
- Do: as H2 with an external mic (AirPods: put them in the case).
- Expect: "Microphone "<name>" disconnected"; `mic.mov` ends then and plays; everything else
  continues.
- Look: as H2.

**H4. Unplug the display being recorded**
- Do: record the external display; after 10 s unplug it (or disconnect Sidecar).
- Expect: the bar (moved to a remaining display) shows "Source closed — Switch source · Stop";
  choose Switch source → the main display; stop. The external segment ends `end=source_lost`;
  the next segment starts at the switch; the recording finalizes and exports.
- Look: bar, `scshow`, export.

**H5. Sleep mid-recording**
- Do: record 10 s, then Apple menu → Sleep (or `pmset sleepnow`, or close the lid); wake after
  30 s and unlock.
- Expect: after wake the Saved window says "Recording stopped because the Mac went to sleep.
  Everything up to that point is saved."; `state: finalized`; journal `stop` with
  `"reason":"sleep"`; the files play up to the sleep.
- Look: Saved window, `scshow`.

**H6. Quit during a recording**
- Do: (a) record, tray → Quit. (b) `SC_DEV_PID_FILE="$TMPDIR/sc-app.pid" just run`, record, then
  in another terminal `kill -TERM "$(cat "$TMPDIR/sc-app.pid")"`. (c) Optional: log out during a
  recording.
- Expect: the app exits within a few seconds; `state: finalized` (not `recovered`); journal `stop`
  reason `quit` (a, c) or `signal` (b). If an export was running instead, its `.part` is gone and
  no `ffmpeg` is left.
- Look: `scshow`, `pgrep -l ffmpeg`.

**H7. Low disk (optional, disk image)**
- Do:
  ```bash
  hdiutil create -size 3g -fs APFS -volname SCLow "$TMPDIR/sclow.dmg" && hdiutil attach "$TMPDIR/sclow.dmg"
  scfill() { dd if=/dev/zero of="/Volumes/SCLow/$1" bs=1m count=$(( $(df -m /Volumes/SCLow | awk 'NR==2{print $4}') - $2 )); }
  scfill fill1 1500                              # leaves about 1.5 GB free
  SC_PROJECTS_DIR=/Volumes/SCLow just run
  ```
  Record the main display. After 10 s, in another terminal (with `scfill` defined there too):
  `scfill fill2 300` (leaves about 300 MB, under the 500 MB stop threshold). Afterwards, with
  under 1 GB free, try to start a new recording. Clean up: quit, `hdiutil detach /Volumes/SCLow`, `rm "$TMPDIR/sclow.dmg"`.
- Expect: at start (under 2 GB free) the bar shows "Disk almost full: … left"; after `fill2` the
  recording stops by itself and the Saved window says "Recording stopped because the disk is
  full."; `state: finalized`, journal `stop` reason `disk`; the files play. Starting with under
  1 GB free fails with "not enough free disk space …".
- Look: bar, Saved window, panel error, `scshow` (with `SC_PROJECTS_DIR=/Volumes/SCLow`).

**H8. Frames-dropping hint**
- Do: only if it shows up naturally (e.g. 60 fps at native on a big display while compiling).
- Expect: the bar shows "Frames are dropping: try 30 fps or 1× next time".
- Look: bar, `dropped` in `scshow`.

---

## 7. Crash safety

**K1. Kill and relaunch**
- Do: `SC_DEV_PID_FILE="$TMPDIR/sc-app.pid" just run`; record the main display with mic and
  system audio; switch source once; after 15 s `kill -KILL "$(cat "$TMPDIR/sc-app.pid")"`. Run
  `just run` again.
- Expect: on relaunch the panel shows "A recording from a previous session was recovered." with
  Show in Finder; `state: recovered`; the last segment ends with `end=recovered`; at most about 1 s is
  lost per track; every track file plays; `"$SC" export "$(sclast)"` writes an MP4 that plays.
- Look: panel, `scshow`, QuickTime, the export.

**K2. CLI recovery**
- Do: repeat K1's kill, but do not relaunch the app; run `"$SC" recover`.
- Expect: the CLI lists the project as recovered; a second `recover` changes nothing.
- Look: CLI output, `scshow`.

The scripted kill points (`after_switch_begin`, `after_segment_prepare`, `after_segment_open`)
are covered by `just killtest`.

---

## 8. A/V sync: clap

The flash-and-beep test (`just sync-test`) measures system audio and mic automatically. The camera
is only automated where its full-screen flash is detectable; this step is the camera check.

**C1. Clap**
- Do: record the main display with the camera and mic on for 10 s; in view of the camera, clap
  your hands sharply three times, about 2 s apart. Stop. Then:
  ```bash
  target/debug/sc-devtools sync clap "$(sclast)"
  ```
- Expect: for each clap the tool prints the mic transient time and the camera frame with the most
  motion near it, and the offset in ms; the frame it shows has your hands touching (confirm by
  eye). Offsets within one frame (33 ms at 30 fps). Write the three offsets in §11.
- Look: the tool's output and the frames it names.
- If `sync clap` is not available on this build: put camera video and mic audio in one file and
  watch it in QuickTime:
  ```bash
  d="$(sclast)"; third_party/out/macos-arm64/ffmpeg -v error -i "$d/tracks/camera.mov" -i "$d/tracks/mic.mov" \
    -map 0:v -map 1:a -c copy "$TMPDIR/clap-check.mov" && open "$TMPDIR/clap-check.mov"
  ```
  Both tracks share the recording's start (check that `first_sample_offset_ns` is 0 for both in
  `project.json`; otherwise the difference is a shift to allow for). Step frame by frame around
  each clap: the sound should land on the frame where the hands meet. Note "by eye" in §11.

---

## 9. Soak (30 minutes)

The owner allowed an agent to run the 30-minute soak (Q7 = yes), so this step is only for a
comparison run or if the agent run did not happen.

**O1. `just soak 30`**
- Do: `just soak 30` with a camera and mic connected and something playing sound. You may keep
  using the Mac, but leave the screen unlocked and awake; two small white flash windows with
  beeps appear at 5 s and at 29 min.
- Expect: the summary below, every threshold met.
- Look: the summary printed at the end (the soak script prints it in this format).

**Soak summary format** (the agent soak report uses the same fields):

```
soak summary v1
run          date=YYYY-MM-DD by=owner|agent minutes=30 macos=… mac=… commit=…
setup        source=display:<id> native, switch display<->window every 5 min, camera=<name> 1080p,
             mic=<name>, system_audio=all, fps=30
screen       frames=… dropped=… dropped_pct=…%            threshold < 0.5 %
segments     count=… gaps=… overlaps=…                     threshold 0 gaps, 0 overlaps
rss_mb       at_2min=… end=… growth=… slope_mb_per_min=…   threshold growth ≤ 50 MB
cpu_pct      ours avg/max=…/…  replayd avg/max=…/…  VTEncoderXPCService avg/max=…/…
stream_stopped count=…                                     threshold 0
audio        mic: drift_ns=… gaps=…   system_audio: drift_ns=… gaps=…   (count-based vs host time)
camera       frames=… dropped=…
sync_ms      start: system_audio=… mic=…   end: system_audio=… mic=…   threshold |end| ≤ 33
verdict      PASS|FAIL (list failed thresholds); ADR-010 frame copy: copy|no copy (why)
```

- Rule for the verdict: frame copy (ADR-010) is recommended only if SCK stalls,
  `StreamStopped` appears or delivery collapses; otherwise no copy. A run shorter than 30 min is
  "regression only".
- Recordings are deleted after the summary unless you keep them on purpose; never commit them.

---

## 10. Release bundle (owner only)

The release bundle is `com.simplecapture.desktop`, sandboxed, hardened runtime, signed as
`scripts/local-bundle.sh` finds (Developer ID, the local certificate, or ad hoc). It has never
been granted anything, so it **will** prompt; that is what this section tests (ADR-028, Q8).
Agents never launch it. Quit the dev app (`just run`) first so only one tray icon is in the menu
bar.

**B0. Build and inspect**
- Do: `just bundle` (`scripts/local-bundle.sh --dmg`). The bundle is
  `target/skia/release/bundle/macos/simple-capture.app` (the path is printed). Then:
  ```bash
  APP="target/skia/release/bundle/macos/simple-capture.app"
  codesign -dv --entitlements - "$APP" 2>&1 | grep -E 'flags|Identifier|app-sandbox|camera|audio-input'
  plutil -p "$APP/Contents/Info.plist" | grep -E 'UsageDescription|CFBundleIdentifier'
  ls "$APP/Contents/MacOS"
  scripts/mas-check.sh --dmg --adhoc "$APP"   # drop --adhoc for a Developer ID build
  ```
- Expect: `runtime` in the flags (hardened runtime), `Identifier=com.simplecapture.desktop`, the
  app-sandbox, camera and audio-input entitlements, the three usage strings (camera,
  microphone, system audio), only `sc-ffmpeg` and `sc-ffprobe` beside the app (no
  `sc-gifski`), and mas-check passing.
- Look: the command output.

**B1. Never-granted: onboarding and lists without a prompt**
- Do: `open "$APP"`. Tray → Open Recorder (on a first launch the recorder opens by itself).
  Click the Windows and Apps tabs. Click "Permissions needed".
- Expect: no prompt appears from opening the app, the panel, the tabs or the onboarding window
  (status is read without asking). Windows/Apps say "Listing windows and apps needs
  Screen Recording permission." with Permissions… and Use the System Picker…. Onboarding shows "Not asked yet" (or the real state) for
  all three.
- Look: screen, §12.

**B2. Never-granted: record through the system picker**
- Do: System… (System Picker) → a display → Whole Display; System audio All; Record 15 s with music
  playing; stop; export. Repeat once with a window.
- Expect: the macOS picker works without a Screen Recording grant (picking is consent for that
  recording). Note in §12 every prompt or alert (Screen Recording prompt, "bypass the private
  window picker" alert, a reminder) with its exact wording. Note whether `system_audio.mov` has
  sound on the picker path.
- Look: screen, `scshow`, QuickTime, §12.

**B3. After a rebuild**
- Do: `just bundle` again (any trivial rebuild), `open "$APP"`, repeat B2 once.
- Expect: record whether macOS asks again and what it asks (an ad-hoc app is a new app to TCC
  after every build).
- Look: §12.

**B4. Grant Screen Recording; whole-app exclusion re-test**
- Do: onboarding → Screen Recording → Continue (write down the prompt; only macOS's prompt shows,
  and System Settings opens only from its button or from Open Settings…), grant it in System
  Settings as macOS asks, and relaunch as macOS suggests. Quit the app, then:
  ```bash
  open -n --env SC_EXCLUSION=app "$APP"
  ```
  Record the **main display** from the Displays tab (own chooser, not the picker) with the floating
  bar visible for 15 s; during it open the recorder panel, the switch popover and the tray menu.
- Expect: none of our windows or menus in any frame (§0.4), now through the whole-app filter
  (`excludingApplications`). Write PASS/FAIL in §11; this decides whether whole-app exclusion
  works in a signed bundle (ADR-010).
- Look: QuickTime frame by frame.

**B5. Camera and microphone prompts**
- Do: onboarding → Camera → Continue; Microphone → Continue. Then record with a camera and mic.
- Expect: each prompt shows our usage string: "simple-capture records your camera when you turn
  the camera on for a recording." / "simple-capture records your microphone when you choose a
  microphone for a recording."; after granting, the recording has `camera.mov` and `mic.mov`.
- Look: the prompts, `scshow`, §12.

**B6. Clean up**
- Do: quit the bundle. Optionally remove its grants in System Settings → Privacy & Security
  (your call; never needed for the dev host).
- Expect: no simple-capture icon left in the menu bar; the dev host's grants are unchanged (the
  next `just run` shows no prompt).
- Look: menu bar, `pgrep -lf "simple-capture.app"` prints nothing, §12.

**B7. First launch and opening it again**
- Do: with the bundle quit, start it as on a new Mac, with an empty data folder:
  ```bash
  d=$(mktemp -d); open -n --env SC_DATA_DIR="$d" "$APP"
  ```
  Close the recorder panel, then open simple-capture again while it runs (double-click it in
  Finder, or `open "$APP"`). Change one recorder setting (for example 30 → 60 fps), quit from
  the tray, and start it once more with `open -n --env SC_DATA_DIR="$d" "$APP"`.
- Expect: the first launch opens the recorder panel by itself, without a prompt. Opening the
  running app again brings the panel back. The last launch shows only the menu-bar icon (it is
  no longer a first launch). No focus change other than the panel itself.
- Look: screen, menu bar, §12.

---

## 10b. Camera and Preview window (M2)

Choose a camera in the recorder panel first. The OBSBOT, FaceTime HD, EOS Webcam Utility and
iPhone cameras all work on the build Mac.

**M1. Preview window appears with the panel**
- Do: open the recorder panel (tray → Open Recorder), pick a camera, source = the whole display.
- Expect: a "Preview" window shows the video as it will be recorded: the screen in its frame and
  the camera in a circle, not mirrored; the camera light is on. Closing the panel turns the camera
  off and hides the Preview. Its close button unticks "Show the Preview window".
- Look: Preview window, camera light.

**M2. Place, snap, resize, zoom**
- Do: in the Preview, drag the camera around, near the edges, corners and centre lines; drag a
  corner handle out and in; scroll on it. Move the Preview window itself and reopen the panel.
- Expect: the camera follows, snaps to the margins and centre lines, grows and shrinks, zooms, and
  never leaves the frame; the Preview reopens where you left it.
- Also: resize the Preview by its edges and corners, and drag it to the other display if there is
  one, and try full screen (green button). The picture stays centred and the camera sharp (the
  screen part is a once-a-second snapshot at the window's point size, so it is softer), and the
  dashed outline and handles stay on the camera (a fast resize may lag a frame, then catch up).
- Look: Preview window.

**M3. Shape, framing, mirror, border, shadow**
- Do: in the panel's Camera section try every shape, the Corners slider, S/M/L, the four corner
  buttons, Mirror, Border, Shadow, "In the video", and Reset framing.
- Expect: the Preview and the panel's little preview change at once and match; the Preview's
  dashed outline and handles move with the camera.

**M4. Video Effects**
- Do: press Effects… in the Camera section.
- Expect: macOS's Video Effects panel opens for the camera and the Preview shows the effect.

**M5. Other sources and frame shapes**
- Do: switch the source to a window, an app, a region; change the frame to 9:16 and 1:1.
- Expect: the Preview always shows the real output, and the camera stays inside the frame.

**M6. Record, move the camera, export**
- Do: record for about 15 s; at 5 s drag the camera in the Preview to another corner, at 10 s
  untick "In the video", stop. Check the control bar's timer counts up, drag the bar by its grip,
  and check the Saved window's duration and "Recorded" list; press Export Video.
- Expect: the export is one MP4 with the screen, the camera staying put until about 5 s, then
  following your drag, and gone from about 10 s, and the mic and system audio mixed; the Preview
  never appears in it. After Stop (the panel is hidden) the camera light goes off and the Preview
  closes.
- Look: the export in QuickTime, the camera light.

**M7. The camera survives a crash**
- Do: start a recording with the camera, move it in the Preview, then `kill -9` the app (or Force
  Quit) and relaunch.
- Expect: the recovered recording exports with the camera, including the move (up to 0.2 s of the
  last motion may be lost).

## 10c. Editor (M3)

Record about 30 seconds with screen, camera and mic (talk, and show something that moves), then
stop. The editor opens by itself. Check, in order:

| # | Step | Expected |
|---|---|---|
| E1 | Look at the editor | Preview of the composed video on top; inspector on the right (Clip, Text, Camera, Frame, Audio); timeline with thumbnails and a waveform filling in within a few seconds |
| E2 | Space; Space again after a few seconds | Plays with sound from the playhead, picture and sound in step; pauses |
| E3 | Click and drag on the ruler | The playhead follows and the preview shows that moment |
| E4 | Put the playhead somewhere and press S | The clip splits there |
| E5 | Click a clip, press ⌫ | It is removed and the gap closes (ripple); playing across the new cut has no click |
| E6 | Shift-drag a range on the ruler, ⌘X, move the playhead, ⌘V | The range moves to the playhead; the camera in the pasted piece is where it was when recorded |
| E7 | Select a clip, set 2× in the Clip tab, play it | Twice as fast, voice at the same pitch; the clip shows 2× |
| E8 | Drag a clip's yellow edge (select it first) | Trims; the timeline gets shorter or longer as you drag, applied on release |
| E9 | Drag a clip body sideways | A blue marker shows where it will land; release reorders |
| E10 | ⌘Z repeatedly, then ⇧⌘Z | Every edit undoes and redoes in order |
| E11 | Camera tab: change shape, size, corner; drag the camera in the preview; scroll on it | The preview updates; orange keyframe marks show on the timeline; "Use Everywhere" makes one placement for the whole video |
| E12 | Audio tab: lower the microphone, mute system audio | Playback and the export follow |
| E13 | Frame tab: 9:16, then a gradient background | The preview reshapes and letterboxes with the background |
| E14 | Export → 1080p | Progress in the toolbar; "Exported. Show in Finder"; the file plays with every edit |
| E15 | Close the editor, tray → Edit Last Recording | The editor opens with the edits kept (autosaved) |
| E16 | Recorder panel → When Recording Stops → Show Summary; record again | The Saved window appears instead; its Edit… button opens the editor |
| E17 | Light and dark appearance | Both look right |
| E18 | Record 30 s talking with a few long pauses; editor → Remove Silences… | The pauses are marked red on the timeline; the count and total update as you move the level or pick 0.5 s / 1 s / 2 s |
| E19 | Remove | The marked pauses are gone in one step; speech keeps a short breath at each cut; ⌘Z brings them all back |
| E20 | Mute the system audio track in Audio, open Remove Silences again | Only the microphone counts: music in the muted track no longer hides the pauses |
| E21 | Pause on an email address; Blur (or B) | A box appears over the middle of the screen for 3 s and the preview shows a mosaic there; a Blur item appears in its own lane |
| E22 | Drag the box over the address and resize it from a corner; switch it to Black | The preview follows; the camera bubble and text stay on top |
| E23 | Change the frame to 9:16 or add padding | The box stays on the same screen content |
| E24 | Drag the Blur item's edges on the timeline; cut a range before it; ⌘Z | It moves and ripples like text; undo restores it |
| E25 | Export | The exported video hides the area for exactly that stretch |
| E26 | Record 30 s with screen, camera and mic; open the editor | The timeline shows, top to bottom, Text, Blur (once there is one), Screen (system audio waveform) and Camera (microphone waveform), as on the phone; the chain button between Screen and Camera is on (linked) |
| E27 | Linked: split, delete a clip, drag a clip | Both tracks change together, as before |
| E28 | Click the chain to unlink; select a camera clip, ⌫ | A striped gap is left; the screen does not move; playing over it shows the screen with no camera and no mic |
| E29 | Drag the camera clip after the gap left | It slides in time and stops at the start; the camera's mouth and voice stay in step |
| E30 | Select a screen clip, ⌫ | A gap on the screen track; the camera fills the frame there; the timeline keeps its length |
| E31 | Select the screen gap, ⌫ | That time leaves every track; text after it moves back |
| E32 | Click the chain again | One step: the camera follows the screen again and the screen's gaps close; ⌘Z brings the separate tracks back |
| E33 | Export while unlinked | The export matches the preview: camera gaps, the full-frame camera and the slid camera clip |
| E34 | Add text; select it | The dashed box sits exactly on the drawn text; the camera and blur boxes sit exactly on the camera and the blurred area |
| E35 | Text tab | Text colour and Background (box, colour, opacity, corners) are separate sections |


Camera takes (ADR-080, owner): record yourself again in the editor. Use a recording with screen,
camera and mic, and one with screen only. Headphones help for CT5.

| # | Step | Expected |
|---|---|---|
| CT1 | Screen-only recording → editor → put the playhead at 0:05 → Record Camera… | A panel with Camera, Microphone (or None) and "Play the video's sound" (off); no window jumps forward |
| CT2 | Record | "Starting the camera…", then 3, 2, 1 (the camera light is already on), then the video plays from 0:05 with no sound and "● Recording 0:00" counts up |
| CT3 | Talk for 8 s, then Stop | "Saving the take…", then the panel closes; a Camera lane appears with a coloured "Take 1" clip from 0:05, a gap before it; the take shows as a bubble from 0:05 and its voice plays only there |
| CT4 | ⌘Z, then ⇧⌘Z | The take leaves the lane in one step and comes back |
| CT5 | Record Camera… again at 0:09 with "Play the video's sound" on (headphones), for 6 s | "Take 2" from 0:09 replaces the end of Take 1 from there on; at no moment do two voices play |
| CT6 | Play across 0:05 and 0:09 | Each take's lips match its voice; the bubble switches cleanly between takes; the video under them is unchanged |
| CT7 | Select Take 1's clip: S (split), drag the right half later, drag its right edge, 2× in Clip, ⌘D, ⌫ | Each works as on a camera clip; trimming stops at the take's end; deleting leaves a gap with no picture and no voice |
| CT8 | Camera tab with the playhead over Take 2; change shape and size, drag the bubble | Only Take 2's bubble changes; it says "Take 2: placement of this take"; over the recording's own camera the tab edits that camera |
| CT9 | Audio tab | "Take 1 microphone" and "Take 2 microphone" have their own volume and mute, which playback and the export follow |
| CT10 | Click the chain to link | Refused with a message until the take clips are deleted |
| CT11 | Export MP4 | The export matches the preview: each take's picture and voice where its clips are |
| CT12 | Recording with screen + camera: Record Camera… at 0:10 for 5 s | Take 1 replaces the recorded camera from 0:10 to 0:15 only; the recorded camera and mic continue after it |
| CT13 | Record a take until the end of the video | It stops by itself at the end and is added |
| CT14 | Start a take and press Cancel during the countdown | Nothing is added; no `.takes` folder is left in the project |
| CT15 | Start a take, talk for 8 s, close the editor window, open the project again | "A camera take recorded at 0:05.0 (0:08.0 long) is not on the timeline yet." Add Take puts it at 0:05 with lips matching; ⌘Z takes it off |
| CT16 | As CT15, but quit simple-capture with `kill -9` in Terminal while recording; then again and choose Delete… | The first is offered and can be added (at most the last second is missing); the second is gone after Delete, and Record Camera… works again |

## 10d. Text (M4)

In the editor with any recording:

| # | Step | Expected |
|---|---|---|
| T1 | Press T | "Your text" appears near the bottom for 3 s from the playhead, selected (yellow box); the Text tab opens |
| T2 | Double-click the text in the preview, type "Hello 👋 world" | The video updates as you type; the emoji is in colour |
| T3 | Try each style preset | Each looks like its button; Box and Inverted put a rounded box behind the lines; Merged joins the boxes of several lines |
| T4 | Change font, weight, italic, size, alignment, line height, spacing | The preview follows; heavy weights are real weights, not smeared |
| T5 | Gradient on; eyedropper; pick a colour from anywhere on screen | The fill uses it |
| T6 | Drag the text; watch the pink guides at the centre and thirds | Snaps to them |
| T7 | Drag a corner handle; drag the round handle above the box | Scales; rotates and snaps at 0°, 15° and 90° |
| T8 | Set In: Typewriter, Out: Slide down, Loop: Pulse; play | Letters appear one by one, the text pulses, then slides away |
| T9 | Drag the text item and its edges on the timeline | It moves and retimes |
| T10 | Delete a range that covers the text; undo | The text goes with it; undo brings both back |
| T11 | ⌘C, move the playhead, ⌘V | A copy appears at the playhead |
| T12 | Export 1080p and 720p | The text looks identical in both and in the preview |
| T13 | Choose the Inverted preset, then change Text colour and Background colour | Text colour changes the letters and Background colour the box |
| T14 | On a 3 s text, set In to fade and drag its duration to the end; then add a 1 s Out fade | The In slider reaches 3 s and the fade lasts the whole clip; with the Out added, a note shows them sharing the clip (2.25 s, then 0.75 s) and the text peaks once, at the hand-over |

## 10e. Export sheet (M5)

In the editor with any recording, press ⌘E:

| # | Step | Expected |
|---|---|---|
| X1 | Look at the sheet | Format tabs MP4, WebM, GIF, MOV; codecs, encoder, quality, fps, size; an estimate line with size range and time |
| X2 | Change the size to 720p, then type a width | The other side follows (aspect locked); the estimate updates |
| X3 | Pick fps 60 on a 30 fps recording | The sheet says it exports at 30 (capped at the recording's rate) |
| X4 | MP4 + HEVC, export; open in QuickTime | Plays; ⌘I shows HEVC |
| X5 | MP4 + AV1 + Opus | Marked "less compatible"; plays in Chrome and VLC |
| X6 | WebM VP9 + Opus, then VP8 + Vorbis | Both play in Chrome and Firefox with the right colours |
| X7 | MOV ProRes 422 + PCM | Plays in QuickTime; large file |
| X8 | GIF (Palette on macOS, gifski on Windows and Linux) at 15 fps, 480p, loop 3 times | Plays in Safari, Chrome and Firefox at normal speed, three times then stops |
| X9 | GIF palette mode, 64 colours, dither off | Visible banding; plays at the chosen speed |
| X10 | Fast encoder on a 5K recording with H.264 at Original | A warning that hardware H.264 stops at 4096 px |
| X11 | Save the settings as a preset, switch format, apply the preset | Every setting comes back; delete removes it |
| X12 | Close and reopen the sheet | Each format kept its last settings |
| X13 | Start an export and press Cancel | "Export cancelled"; no `.part` file left |
| X14 | After an export: Show in Finder, Copy (paste into Finder or Messages), Open | Each works |
| X15 | Output folder: choose another folder; name template `{title} {size}` | The file lands there with that name; a second export gets " 2" |
| X16 | With the app closed, add `"uses": [{"id": "test", "name": "music"}]` at the top level of a copied project's `project.json`; open it, then the export sheet; rename the project | The editor and the sheet say the project uses music, which this version can't show or export; the export still works; the `uses` line is still in the file |

## 10f. Recording controls (M7)

| # | Step | Expected |
|---|---|---|
| R1 | Start a recording from the panel | The bar shows 3, 2, 1, then recording starts; nothing of the countdown is in the video |
| R2 | Start again and press Escape (or Cancel) during the countdown | Nothing records |
| R3 | While recording, press ⌥⇧P (or the pause button); wait 5 s; press it again | The bar says Paused and its timer stops; the tray title shows ❚❚; resuming continues the timer |
| R4 | Stop; look at the editor | Two clips with the paused stretch cut out; playback jumps over it with no click |
| R5 | ⌥⇧R from any app | Starts recording (the last source); ⌥⇧R again stops |
| R6 | ⌥⇧C while recording with a camera | The camera disappears from the recording from then on; again brings it back |
| R7 | Restart in the bar, confirm | The take is gone (not in the Library) and a new recording starts |
| R8 | Settings → Show frame rate and drops; record | The bar shows fps, dropped frames and drift |
| R9 | Panel open, a microphone chosen; speak | The level bar under the microphone moves; it turns orange near the top |
| R10 | When Recording Stops → Export; record | The summary shows the export running with the format you exported last |
| R11 | Turn on "Move the recording to the Trash after a quick export"; export from the summary | The project folder is in the Trash after the export finishes; the exported file is kept |
| R12 | Panel → Camera Only; record 10 s talking | The Preview window and the panel picture show the camera filling the frame; the recording is the camera with your voice, no screen |
| R13 | Screen + Camera, then Screen | The camera section appears and goes away; Screen returns to the display or window you had |
| R14 | While recording the screen, switch source → Camera | The camera fills the frame from then on and the corner camera hides; switching back to a display brings the corner camera back |
| R15 | Panel → Starting and Shortcuts → click "Pause or resume", press ⌃⌥P | It shows ⌃⌥P; ⌃⌥P now pauses a recording and ⌥⇧P does nothing; the bar's Pause tooltip says ⌃⌥P |
| R16 | Give "Switch source" the same keys as "Start or stop recording" | An orange note says it is also used for the other action; Default puts it back |
| R17 | Click a shortcut, press Delete; click another, press Escape | The first shows None and no longer works; the second keeps its keys |
| R18 | While recording, hover each button in the bar | The bar's message area says what the button does (and its shortcut); the normal tooltip shows too |
| R19 | Plug in an iPhone, unlock it, tap Trust; panel → Source → iPhone | Within a few seconds the phone is listed with a USB tag; it is not in the camera menu |
| R20 | Pick it, Screen + Camera, record 20 s while using the phone | The Preview shows the phone's screen live with your camera in the corner; the recording is phone-shaped (portrait or landscape) and smooth |
| R21 | Rotate the phone while recording | The picture follows the new shape |
| R22 | Unplug the phone while recording | The bar says the source closed; Switch… or Stop work |
| R23 | iPhone tab → Open iPhone Mirroring; pick the iPhone Mirroring item (Wireless) and record | The mirrored phone records like a window; with system audio on, the phone's sound is in the recording |
| R24 | Camera Only, frame 9:16, Camera → Fill; record | A vertical video filled by the middle of the camera, no bars; Fit gives the whole camera with the background above and below |
| R25 | Screen, frame 9:16, a wide window, Picture → Fill | The window's middle fills the frame; blur boxes stay on their content in the editor and the export |
| R26 | Region… and Click a Window | The screen stays visible (lightly dimmed) while choosing |
| R27 | Screen only (no camera); open the Preview | No camera box or handles in it |
| R28 | Grant Screen Recording in System Settings, return to Permissions | It reads Granted |
| R29 | Panel open; plug in a USB camera or microphone, then unplug it | The menus gain and lose it within a few seconds, without reopening the panel |
| R30 | Screen + Camera; click the Preview, press the arrow keys (and with Shift) | The camera moves a little (Shift: further) and stays where it lands |
| R31 | Camera → Quality → 1080p, 60 fps (and 720p) | The Preview's camera changes format at once (Diagnostics/log shows the new format); recordings use it |
| R32 | Record a window; resize it mid-recording; stop | The editor shows a new section from shortly after the resize, at the new size, with no black area or squashing |
| R33 | macOS 14 or Windows: Highlight clicks on; record a window, click around in it; export | Each click shows a yellow ring that grows and fades where you clicked, in the editor and the export; with Fill it follows the crop |
| R34 | iPhone over USB as the source; start recording, then press play on a YouTube video (starting pauses it); record 15 s; open the editor | Audio tab lists Device sound with a waveform; the export plays the phone's sound in step with its picture; muting Device sound silences it |
| R35 | Connect AirPods (or another Bluetooth headset) as the microphone; record 10 s while talking | The editor shows the mic waveform and the export has your voice (headset mics run at 16–24 kHz) |
| R36 | While recording a display, click the menu bar icon, then click it again; reopen it and choose Pause, then Stop | A menu opens under the icon and closes on the second click; Pause and Stop work; the menu never appears in the recording; when not recording the icon shows the normal menu |
| R37 | Source → System Picker…, cancel it; then pick a window with it, record 5 s, stop; quit the app | After the cancel, and again after the recording ends, the app is no longer listed in the menu bar's Sharing (screen sharing) menu; nothing is listed after quitting |
| R38 | With Screen Recording off for simple-capture (never granted, or denied once), launch it, open the panel with a display source and leave it 30 s; then choose Deny or Open System Settings on the one prompt Continue raises | macOS asks only when you press Continue in Permissions; Deny leaves System Settings closed; no prompt comes back on its own, however long the panel stays open |
| R39 | Choose an iPhone plugged in by cable as the source, with Show preview on; switch the shape through Original, 16:9 and 9:16 | The Frame thumbnail shows the phone screen within a second or two and takes each shape; the Preview window reshapes to each shape (tall for Original and 9:16), keeping its bottom-right corner |
| R40 | Choose a Bluetooth headset as the microphone, quit, turn the headset off, reopen and record 5 s | The Microphone menu shows Not connected with a note naming the mic recordings will use; the recording starts and has that mic's sound. If a start ever fails after the countdown, the panel comes back with the error |
| R41 | Record a display with the camera bubble and Show preview on; switch to a window; then drag the bubble in the Preview window | The Preview keeps showing the window, as the recording does; it never goes back to the display |
| R42 | Open iPhone Mirroring, then open the recorder | The iPhone's camera and microphone are listed as In use by iPhone Mirroring and can't be chosen; one already chosen shows a note, and recording uses the Mac's default camera or mic instead. Nothing freezes |
| R43 | With an iPhone's Continuity Camera stuck or busy, launch simple-capture | The menu bar icon appears within a few seconds; a camera that won't start shows an error after about 8 s instead of freezing the app |
| R44 | While macOS's camera system is stuck (`system_profiler SPCameraDataType` never finishes), launch simple-capture and click its menu bar icon | The menu opens; the recorder opens and records the screen; the Audio section says the camera system isn't responding and that restarting the Mac fixes it |
| RM1 | While recording, press ⌥⇧M three times a few seconds apart, once while paused; stop | The project's `recording.markers` lists m1 to m3; the one placed while paused sits where the pause starts |
| RM2 | Panel → Starting and Shortcuts | "Add a marker" is listed with ⌥⇧M and can be changed like the others; Countdown offers Off, 3, 5 and 10 seconds |
| RM3 | Open RM1's recording in the editor | Orange flags on the ruler at each marker (hover shows the label); the one from the pause sits on the cut |
| RM4 | Press `'` and `;` repeatedly; cut out the stretch holding one marker; speed another clip up 2× | The playhead jumps to the next and previous flag; the cut-out marker's flag disappears; the sped-up one moves with its clip |
| RM5 | Library › Your Devices with sharing on | "Let paired devices control recording" is shown and on; it stays as set after quitting and reopening |
| RM6 | iPhone (paired, same Wi-Fi) → Your Devices → this Mac → Remote | The phone shows Idle and the Mac's source; the Mac's bar (once recording) shows a Remote chip |
| RM7 | On the phone, Record | The Mac counts down (the phone shows "Starting in 3…") and records; the phone's timer ticks with the bar's |
| RM8 | On the phone, Pause, Resume, Mark (long-press: type a label), Camera, Stop | Each happens on the Mac within a moment; Stop shows Saving, then Idle; the editor shows the phone's marker with its label |
| RM9 | Tap Stop twice quickly on the phone | One stop; the second tap does nothing (it says the recorder changed) |
| RM10 | With no source chosen on the Mac (fresh settings), tap Record on the phone | The phone says "Choose what to record on the Mac first"; the Mac does not record |
| RM11 | Switch Source on the phone → another display; then Pick on Mac | The recording switches display; Pick on Mac shows the picker on the Mac |
| RM12 | Turn "Let paired devices control recording" off; try the phone | The phone says remote control is off on this Mac; Forget the phone on the Mac: it can't control recording any more |
| DC1 | iPhone (paired, same Wi-Fi) → Your Devices → this Mac → Record for this Mac, Camera for Mac (Front) and Mic for Mac on; on the Mac, Panel → Screen + Camera | The Camera menu lists "<iPhone> (simple-capture)", and so does the Microphone menu; choosing them shows "Ready · front camera" and "Ready" under the menus |
| DC2 | Close Record for this Mac on the phone (or lock it); press Record on the Mac | The start is refused: "Open simple-capture on <iPhone> and choose Camera for Mac." with "Record without <iPhone>"; that button records without the phone (no camera, the Mac's mic) and the phone stays chosen for the next recording |
| DC3 | Phone back in Record for this Mac; record 30 s with one pause; clap on camera once after the start and once after the pause; stop | The bar shows a green phone chip while recording; the phone shows Ready during the countdown, then Recording and Paused with the Mac; after Stop the Saved window says "Adding <iPhone>'s recording…", then the editor opens with the phone as the camera (picture-in-picture) and its sound |
| DC4 | In DC3's editor, step to each clap | The phone's picture and sound meet the clap within a frame; the paused stretch is cut out on the phone's tracks exactly as on the screen |
| DC5 | Choose the phone as the camera only (the Mac's mic as the microphone); record 20 s | The phone's sound is in the project as an extra, muted microphone track; unmuting it plays in step |
| DC6 | Choose the phone as the microphone only (Mic for Mac on the phone, Camera off); lock the phone after the start; record 60 s | Recording carries on with the phone locked; the editor has the phone's sound in step with the screen |
| DC7 | While recording with the phone, turn its Wi-Fi off for 20 s, then on; stop a minute later | The chip turns amber while it is away and green again; the merged tracks stay in step after the gap (`.sync/<device>.jsonl` has bursts from before and after) |
| DC8 | Record with the phone and open the project in the editor before it lands (wait under 20 s with the phone's app in the background, so the copy pauses) | The editor opens with "Adding <iPhone>'s recording…"; once copied the banner reads "<iPhone>'s recording is ready — Reload"; Reload keeps your edits and shows the phone's camera |
| DC9 | Record with the phone; quit simple-capture on the Mac (or force-quit it) before the phone's recording lands; start it again with the phone in Record for this Mac | The recording is in the Library; within a minute of the phone being online its recording is copied and merged without asking |
| DC10 | Record with the phone as the camera for 60 minutes | The Mac's merge reports no drift warning; lip sync at the end matches the start (60-minute drift check) |
| DC11 | Call the phone while it records for the Mac | The chip turns red ("stopped: a phone call"); after Stop, what it recorded before the call is merged |
| DC12 | Panel → Screen + Camera; choose a Mac camera, look at the Preview window; then choose "<iPhone> (simple-capture)" as the camera with the phone in Record for this Mac, Camera for Mac (Front) (ADR-088) | The Preview window shows the phone's bubble where the Mac camera's was, with the same shape, size, corners, border and shadow, dashed outline and four handles; within a second it shows the phone's picture (about 4 a second), the right way round as the recording will be (front camera: as the Mac camera with the same Mirror setting) |
| DC13 | Before recording, drag the phone's bubble to the top-left and make it bigger; record 10 s; during the recording drag it to the bottom-right; stop and let it merge | The editor shows the phone's camera starting top-left at the bigger size and moving bottom-right at the moment you dragged it |
| DC14 | With the phone's bubble showing, wave a hand in front of the phone | The picture follows within about half a second; it is never mistaken for the recording's quality (the merged camera is sharp) |
| DC15 | With the phone's bubble showing, turn the phone's Wi-Fi off (or leave Record for this Mac); then back on. Also: an iPhone build without the preview; then Record with the phone and open the editor before it lands (DC8) | Off: within about 2 s the bubble shows the grey placeholder with a struck-through phone and "<iPhone> camera · No picture" (never an empty hole); back on: the picture returns. Older build: the placeholder with "<iPhone> camera" and no "No picture". Editor before the merge: the bubble shows the phone's last picture (or the placeholder) and can be dragged; after Reload the phone's camera is in that place |
| DC16 | Record with the phone as the camera and stop; open the editor before it lands (DC8); then turn the phone's Wi-Fi off; play and pause (ADR-089) | The bubble reads "<iPhone> camera" over the placeholder exactly as in the Preview window (no words over the phone's last picture, when there is one); with the phone lost and no picture: the struck-through glyph and "No picture"; the words stay while playing; after Reload they are gone and the phone's camera shows |
| DC17 | Choose the phone as the camera and leave its app closed; press Record; choose "Record without <iPhone>"; watch the Preview window; stop; open the Panel again (ADR-089) | While it counts down and records: no phone bubble and no outline or handles in the Preview window (with no Mac camera there is no bubble at all); the editor shows no camera and no "Adding <iPhone>'s recording…"; afterwards the Panel still has "<iPhone> (simple-capture)" as the camera and the Preview window shows its bubble again |
| E44 | Open a recording with a camera in the editor; scrub, trim and split the camera track | The camera lane shows frames from the camera, like the screen lane does, and they stay after scrubbing and edits |
| Y13 | A recording that crashed (end the app from Activity Monitor while recording, start it again) → Library → What Was Recovered… | The sheet says what was kept and left out; Edit opens what was saved |
| E36 | Record a 16:9 frame from one window, switch to a much wider window; in the editor put the playhead in the second part → Frame → This section → Fill, drag Keep to Left | Only that part changes: it fills the frame and keeps its left side; the first part is unchanged; the export matches |
| E37 | J, J, L, L, L, K in the editor | J plays backwards at 1× then 2× (silent, with ◀◀ 2× by the time); L plays forward with sound, again 2×, again 4× (silent); K stops |
| E38 | Turn Snap off (or press N), drag a text edge near a cut | It no longer jumps to the cut; Snap on again restores it and is remembered next time |
| E39 | Two overlapping text items; Text tab → Bring to Front / Send to Back | The chosen one draws above or below the other in the preview and the export |
| E40 | Frame tab → 4:5 | A portrait 4:5 frame in the preview and the export |
| E41 | Export → WebP, Loop: Several times (3) | It plays in a browser with the right colours and stops after three plays; it is much smaller than the GIF |
| E42 | Add three texts at the same playhead, and two blurs that overlap | Overlapping items stack on separate rows; items that don't overlap share the first row; the timeline grows to fit |
| E43 | Scrub the timeline, switch to another app and back, scrub again | The screen track's pictures stay; Play works after changing a text's animation time |

## 10g. Library, About and Diagnostics (M6, M7)

| # | Step | Expected |
|---|---|---|
| Y1 | Tray → Library… | Every recording, newest first, with a picture, date, length and size |
| Y2 | Type in Search | The list narrows by title |
| Y3 | Double-click a recording | The editor opens it |
| Y4 | Select one → Export… | The editor opens with the export sheet showing |
| Y5 | Select one → Move to Trash → confirm | It leaves the list and is in the Trash (restorable) |
| Y6 | Tray → About simple-capture | Version and licenses; each license opens as text; "Open notices" opens the Rust notices (release builds) |
| Y7 | About → Diagnostics… → Run Self-Test | Lines stream in; "7 passed, 0 failed" on a Mac with the screen grant; Show in Finder finds the report |
| Y8 | Terminal: `simple-capture --self-test` | The same report, printed and saved |
| Y9 | Library: select a recording, click its name, type a new one, Return | The name changes; in Finder the folder is now "<date> <new name>.sc" |
| Y10 | Rename a recording that is open in the editor (from the editor's title) | The title changes at once; the folder follows when the editor closes |
| Y11 | After recording, type a name in the summary's Name field | The Library and the editor show that name; exports use it |
| Y12 | Library: sort by Longest, Largest, Name; ⌘-click and ⇧-click several; ⌘A | Order changes and is remembered; the footer shows the count and size; Move N to Trash asks once |

## 10h. Sandboxed Mac app: the DMG and the Mac App Store (owner only)

The DMG and the store build are the same sandboxed app (ADR-058), so these rows apply to both.
Run them on the DMG first (`just bundle`, or the release's DMG) and again on the store build
before the first submission: `gh workflow run app-store.yml -f tag=v<version> -f submit=false`
uploads it without submitting (docs/RELEASING.md, Mac App Store), and the TestFlight app
installs it. Either keeps its settings in `~/Library/Containers/com.simplecapture.desktop`, and
the two have separate permission grants (Developer ID and Apple Distribution signatures). Quit
every other simple-capture first, and keep only one copy in /Applications (both are
`simple-capture.app` with the same ID). Write each prompt in §12 with "DMG" or "TestFlight" as
the app. A failure here holds the release or the submission: report it.

AS0 can run on this Mac with the dev app, which runs the same code without the sandbox under
the dev host's grants:

```bash
just run
```

| # | Step | Expected |
|---|---|---|
| AS0 | Dev host (`just run`): record a display with TextEdit frontmost; click the floating bar's pause and resume, then type in TextEdit | TextEdit stays frontmost and takes the typing after each click |
| AS1 | Install (drag from the DMG, or from TestFlight) and open it from Launchpad (first launch) | The recorder panel opens by itself; the menu-bar icon appears; no prompt yet |
| AS2 | Close the panel; open simple-capture again from Finder (Applications) or Launchpad | The recorder panel comes back |
| AS3 | "Permissions needed" → Continue for Screen Recording; follow macOS (System Settings, Quit & Reopen); then Continue for Camera and for Microphone | Each prompt names simple-capture (Camera and Microphone with our usage strings); afterwards the Permissions window says Granted for all three and the banner is gone |
| AS4 | Record a display 20 s with a camera, the mic and system audio (music playing) | The editor opens; screen, camera, voice and music play in step; the recording is in ~/Movies/simple-capture |
| AS5 | Record a window 15 s, resizing it once | Only that window is recorded, letterboxed after the resize; none of our windows in it |
| AS6 | Plug in an iPhone or iPad (unlocked, trusted) → the recorder's iPhone tab → record 15 s with sound playing on it | It is listed and its screen and sound are recorded. If it is missing or black, report it: the build may need the `device.usb` entitlement |
| AS7 | Record a display with TextEdit frontmost; click the floating bar (pause, resume) and drag the camera Preview window, typing in TextEdit after each | TextEdit stays frontmost and keeps the typing. No Mac build uses `_setPreventsActivation:` any more; if simple-capture takes focus, report it |
| AS8 | Export MP4 to the default folder | The file is in ~/Movies/simple-capture and plays in QuickTime; Show in Finder finds it |
| AS9 | Export → Choose… another folder (Desktop or Documents) → Export | The file is in that folder and plays |
| AS10 | Tray → Quit; open the app again; export another recording without choosing the folder again | It saves to the folder from AS9, with no "Choose the folder again" message |
| AS11 | Export: pick MP4 with H.264, then HEVC, then GIF, and look at the Encoder row each time | Without touching it, Fast is selected for H.264 and HEVC and Palette for GIF; Best Quality and Best Quality (gifski) are greyed out |
| AS12 | Export MP4, H.264 (Fast) | It plays; `strings <file> \| grep -c x264` prints 0 (VideoToolbox; x264 would write its settings into the file); nothing in the sheet mentions x264 or x265 |
| AS13 | Export GIF (Palette) | The GIF (FFmpeg's palette) plays in a browser |
| AS14 | Optional: export to a folder on another disk | It finishes after a short copy at 100%; it needs free space on the Movies disk, where it is encoded first |
| AS15 | About simple-capture → Privacy Policy | The browser opens docs/PRIVACY.md on GitHub |
| AS16 | About → Licenses → FFmpeg export helper → Source code | LGPL-2.1-or-later; the note says the source is attached to this version's GitHub release, and the Source code button opens `https://github.com/thtmnisamnstr/simple-capture/releases/tag/v<version>` in the browser, which (once the release is published) has `simple-capture-helper-sources.tar.gz`; no x264, x265 or gifski entries |

## 10i. Device link and phone projects (D6, owner)

The device link copies both ways between the Mac app and simple-capture on an iPhone or iPad
(docs/IOS_PLAN.md G.5, ADR-074, ADR-075). Run it on the locally built signed bundle, never under
the dev host (it has no Local Network strings):

```bash
scripts/local-bundle.sh
```

Needs: an iPhone or iPad with the iOS M9 build (or later), on the same Wi-Fi as the Mac, with
at least two finished projects and one exported video; for DL9 a second iPhone or iPad. Keep the
phone unlocked with simple-capture open on Copy to Mac unless a step says otherwise. Write each
Local Network prompt in §12.

| # | Step | Expected |
|---|---|---|
| DL0 | On a Mac that never ran simple-capture (or after deleting `~/Library/Containers/com.simplecapture.desktop/Data/Library/Application Support/com.simplecapture.desktop/link-prefs.json`): open the bundle | The recorder opens with the note "Your Devices is on: …" and the Local Network prompt appears with our wording ("…copy recordings between your own devices."); Permissions shows the Local Network line. Allow. Activity Monitor shows `sc-companion` while the app runs. OK hides the note for good (ADR-081) |
| DL1 | Pair a Device… → type the code on the phone (simple-capture → Copy to Mac → Enter a Code) | The sheet shows a 10-character code (`XXXXX-XXXXX`, no QR code) with a countdown from 2:00; after the phone takes it, the phone appears in the device list with a green dot, and the phone shows this Mac's name |
| DL2 | Pair again, but on the phone type a code shown on another Mac, or an older code | Nothing pairs with this Mac; the countdown keeps running; Cancel closes the code |
| DL3 | Pair a Device… and wait 2 minutes without typing the code anywhere; then type the old code on the phone | "The code works once, for …" counts down to 0:00 and the sheet says "The code has expired." with Show a New Code, then "The code expired before the other device used it. Try again with a new code."; the late code pairs nothing |
| DL4 | Select the phone → Projects → Copy to Mac on a project | Progress with sizes; then "“title” is in the Library."; the Library lists it; it opens in the editor and plays with sound |
| DL5 | Start Copy to Mac on a large project; halfway, press the phone's Home button (or switch apps) | Within a few seconds the sheet says "Paused: open simple-capture on your iPhone or iPad…"; nothing appears in the Library |
| DL6 | Within 10 minutes, open simple-capture on the phone again (Copy to Mac) | The copy goes on by itself from where it stopped (the size does not restart from zero) and lands; the project plays |
| DL7 | Quit simple-capture; System Settings → Privacy & Security → Local Network: turn simple-capture off; open simple-capture (no prompt, no message beyond the sheet), then open the sheet | "simple-capture can’t look for your iPhone or iPad" and "To look for them, simple-capture needs Local Network…"; System Settings does not open by itself. Turn it back on afterwards |
| DL8 | Turn Wi-Fi off on both, connect the phone with a USB cable, open the sheet | Record what happens: the phone may appear (expected) or not (not promised). If it appears, copy a small project |
| DL9 | With two paired phones online, start a copy from one, then press Copy to Mac on the other | Both are listed; buttons are disabled while one copy runs; a copy started anyway says "Another copy is running" |
| DL10 | Select a phone → Forget <name> | It leaves the list and its projects are no longer shown; it comes back only after pairing again (DL1) |
| DL11 | Copy the DL4 project again; then edit it on the phone (trim), and look at the sheet again | First: the card shows "Already on this Mac" and no button. After the edit: "Copy Again", which lands a second Library copy; the first copy is unchanged |
| DL12 | Fill the Mac's disk until less than the project's size is free (or copy a project larger than the free space) | "There isn't enough free space for this copy."; nothing half-copied in the Library |
| DL13 | Library → select a recording → Send to iPhone or iPad… → Send | Progress, then "Sent"; the phone lists the project and plays it. Send it again: "Already on your iPhone" (or iPad) |
| DL14 | In the sheet → Send a video… → pick an MP4 you exported on the Mac | A file panel shows only MP4, MOV, M4V and GIF files; then "Sent", and the video is in the phone's exports (and can be shared from there); sending it again says "Already on your iPhone" |
| DL15 | Select the phone → Videos → Copy to Mac on an exported video → Save… → choose a folder (Desktop) | "Copied “name”. Save it to a folder."; after Save…, Show in Finder finds it in that folder and it plays in QuickTime; saving the same video again gives "name 2" |

Every Apple device copies with every other (ADR-076). Needs: two Macs with this build (B is the
second one), both on the same Wi-Fi; for DL21 two iPhones or iPads with an iOS build that has
adopted ADR-076. "Sharing" below means Copy with Your Devices… is open on that Mac and "Let other
devices copy with this Mac" is on.

| # | Step | Expected |
|---|---|---|
| DL16 | Mac A: Your Devices… → turn the switch off; wait a minute. In Terminal: `dns-sd -B _simplecapture._tcp` | A does not appear in the browse list while the switch is off, nor after the sheet closes or a relaunch; it appears while the switch is on, with or without the sheet (kept sharing, ADR-081) |
| DL17 | Mac A: Pair a Device…. Mac B: Copy with Your Devices… → Enter a Code… → type A's code (lower case, with a space instead of the dash) → Pair | A shows a 10-character code (`XXXXX-XXXXX`, no QR code anywhere) with "The code works once, for 2:00"; B says "Waiting for …"; within seconds both list the other under "Your devices" (a display icon, green dot when sharing) and the code on A goes away |
| DL18 | Repeat DL17 but type one character wrong on B; then type a code that is too short | Wrong character: no pairing; B ends with "The code didn’t match…" (after three tries at most) or "The code expired…"; too short: "That isn’t a pairing code…". Neither Mac lists the other |
| DL19 | Mac B: turn sharing on. Mac A: select B → Projects → Copy to Mac; Videos → Copy to Mac → Save… | B shows "Connected to <A's name>" while A copies; the project lands in A's Library and plays; the video saves and plays. B's own exports in its Library folder are listed; exports saved elsewhere are not (by design) |
| DL20 | Mac A: turn sharing on. Mac B: select a recording → Send to Another Device… → A → Send; then In the sheet → Send a video… | A says "Received “title” from <B>. It is in the Library." and its Library lists it; the video arrives as "Received “name” from <B>. Save it to a folder." with Save…; B says "Sent", and sending the project again says "Already on your Mac" |
| DL21 | Phone 1 shows its pairing code; phone 2 types it. Then copy a project from phone 1 to phone 2 and back | Both phones list each other; copies land on each side (this checks the iOS adoption, not this repo alone) |
| DL22 | Mac A paired with a phone before this build (DL1 on an older build): open the sheet with this build | The phone is still listed and copies still work (old `peers.json` entries read as phones) |
| DL34 | After DL1, in Terminal: `tmutil isexcluded ~/Library/Containers/com.simplecapture.desktop/Data/Library/Application\ Support/com.simplecapture.desktop/link` (on a Mac paired with an older build: open this build once first) | `[Excluded]` (ADR-094): the link keys are left out of Time Machine; the phone stays paired |

AirDrop and the share sheet, no pairing (ADR-077). Needs this build installed (so Launch Services
knows the `.sc` type) and, for DL24 and DL26, an iOS build that declares the same type.

| # | Step | Expected |
|---|---|---|
| DL23 | Finder → ~/Movies/simple-capture | Each recording shows as one item (a document icon, kind "simple-capture project"), not a folder; double-clicking one opens it in the editor; double-clicking a `.sc` folder kept elsewhere copies it into the Library |
| DL24 | Library → select a recording → Share… → AirDrop → your iPhone | A share menu appears under the button (no window jumps forward before the click); the phone receives one item and offers to open it in simple-capture, where it appears in its Library and plays |
| DL25 | On another Mac: AirDrop a recording to this Mac, then Open (or double-click it in ~/Downloads) | simple-capture comes forward with the Library and the recording selected; it plays in the editor; the copy in ~/Downloads is still there; opening it again says "Already on this Mac" |
| DL26 | On the iPhone: share a project to this Mac with AirDrop | As DL25: it lands in the Library and plays |
| DL27 | Editor → export an MP4 → in the "Exported …" toast press Share… → AirDrop → your iPhone | The video arrives in the phone's Photos and plays; Messages and Mail appear in the same menu |

Review fixes (ADR-078): one vocabulary, visible videos, pairing without typing.

| # | Step | Expected |
|---|---|---|
| DL28 | Library footer and Your Devices on the Mac; Settings › Your Devices on the iPhone | Both say "Your Devices", "Show a Code…", "Enter a Code…", "Copy Here", "Send to Device…", "Let Other Devices Copy with This Mac", "Share…"; nothing on the Mac says "Copy to Mac", "Pair a Mac" or "scan" |
| DL29 | Mac: Your Devices → Show a Code… → Send Code with AirDrop… → the iPhone | A share menu appears under the button; the phone receives "Pair with <Mac name>", opens it in simple-capture, and both pair without typing |
| DL30 | iPhone: Your Devices → Show a Code → Send Code with AirDrop… → this Mac, then Open | simple-capture comes forward with Your Devices open, "Waiting for …"; pairing finishes without typing. On a second try, copy the code on the phone and paste it into Enter a Code… on the Mac (Universal Clipboard): it pairs too |
| DL31 | iPhone: send an exported video to the Mac (Send to Device…), with the Mac sharing | The Mac says "Received “name” from <phone>. It is in the simple-capture folder." with Show in Finder, which shows it in ~/Movies/simple-capture; sending it again says it is already there, with no "name 2" |
| DL32 | Mac: select the phone → Videos → Copy Here; then Save… | "Copied “name” to the simple-capture folder." with Show in Finder; Save… moves it to the chosen folder |
| DL33 | Mac: turn on "Let Other Devices Copy with This Mac", then "Keep sharing while simple-capture is open"; close Your Devices; copy from the phone; quit and reopen simple-capture | The phone still sees the Mac after the sheet closes and after the relaunch (no Local Network prompt, since it was allowed before). Turn the switch off: the checkbox goes off too, and after a relaunch nothing serves. On a fresh Mac it is on from the first launch (DL0, ADR-081) |

Handoff (ADR-081). Needs: this Mac and the iPhone (or iPad) signed by the same team (K9LZ5QLRFQ),
signed in to the same Apple Account, Bluetooth and Wi-Fi on, Handoff allowed in System Settings ›
General › AirDrop & Handoff and in the phone's Settings › General › AirPlay & Continuity; the
phone paired with this Mac both ways (DL1) unless a step says otherwise.

| # | Step | Expected |
|---|---|---|
| HO1 | iPhone: open a project that is not on the Mac in the editor. Mac: click the simple-capture Handoff icon at the end of the Dock (or in ⌘-Tab) | simple-capture comes forward; Your Devices opens over the Library with "Copying “title” …" and progress; then the editor opens the landed project, which plays; the Library lists it once |
| HO2 | Repeat HO1 with the same project (now in the Library) | The editor opens the Library's copy at once, without Your Devices and without a second copy |
| HO3 | Mac: open a project in the editor. iPhone: open the App Switcher (or the Dock on iPad) and tap the simple-capture Handoff banner | The phone opens that project (copying it first if it does not have it, as its own rules say). Close the editor on the Mac: the banner goes away within a few seconds |
| HO4 | Forget the phone on the Mac (or use an unpaired phone with the same account), then HO1 | Your Devices opens with "Pair <phone name> in Your Devices to continue its projects here."; nothing is copied |
| HO5 | HO1 with Local Network access off for simple-capture on the Mac (DL7) | Your Devices shows its denied state or the copy's failure; no prompt, no crash; the Library is unchanged |

Link reliability (ADR-082). Needs: the phone paired both ways (DL1), this Mac sharing.

| # | Step | Expected |
|---|---|---|
| LR1 | Mac: open Your Devices and select the phone ten times in a row, closing and reopening the sheet each time | Projects and Videos both list every time; nothing says "busy" or "Another copy is running" |
| LR2 | HO1 with the phone's project not on the Mac, five times with different projects | Each copy starts, finishes and opens; none fails with "busy" while Your Devices lists the phone |
| LR3 | Start copying a large phone project to the Mac; on the phone go to the Home Screen for 10 s, then open simple-capture again (Wi-Fi stays on) | The Mac shows Paused, then within a few seconds of the phone's app coming back the copy continues by itself, without turning Wi-Fi off and on |
| LR4 | LR3, but leave the phone's app in the background | The copy stays Paused (it may try again every few seconds); 10 minutes after it first paused it ends with "simple-capture on the iPhone stayed closed. Open it and try again." |
| LR5 | Mac on battery, System Settings › Lock Screen › "Turn display off on battery when inactive" at 1 minute; copy a project of several GB from the phone (or from the Mac to the phone) and leave the Mac alone | The display may turn off but the Mac does not sleep: the copy finishes. `pmset -g assertions` during the copy lists `sc-companion` with "Copying …" or "Another device is copying with this Mac" |
| LR6 | iPhone: send a project to the Mac and, at the same moment, list the Mac from a second device (an iPad) | Both work; the iPad listing does not say busy |
| LR7 | Mac: `ls ~/Movies/simple-capture/.sc-incoming/link-staging` after a push that was cancelled half-way; set a folder's date back (`touch -t 202601010000` on it and everything in it); turn sharing off and on | Items untouched for more than 7 days are gone; the newer ones stay |
| LR8 | iPhone: Your Devices → Show a Code → Send Code with AirDrop… → this Mac, then Open | The Library shows "Pair with “<phone name>”?" and "Pair only with your own devices. A paired device can copy projects and videos to and from this Mac." with Cancel and Pair. Cancel: nothing pairs, Your Devices does not open. Repeat and press Pair: Your Devices opens, "Waiting for …", and pairing finishes |
| LR9 | iPhone: open a project the Mac does not have; turn off "Let Other Devices Copy" on the phone (or quit its app); Mac: accept the Handoff | Your Devices opens and says "Open simple-capture on <phone name> and turn on Your Devices, then try again." |
| LR10 | Editor → Export → Cancel while exporting | The status line reads "Export cancelled." (British spelling, as "colour" elsewhere on the Mac) |
| LR11 | iPhone: send a project of a few hundred MB to the Mac (Your Devices open on the Mac) | Your Devices shows "Receiving “<title>” from <phone> · X of Y · About N minutes left" with a bar that fills; the row goes when it lands and the result says it is in the Library (ADR-091) |
| LR12 | iPhone or a second Mac: Copy Here a Mac project and a Mac video while Your Devices is open on the Mac | The Mac shows "<device> is copying “<title>” · …" for each in turn, with time left, and the rows go when each finishes |
| LR13 | LR11, then turn Wi-Fi off on the phone midway | The Mac's row goes within a minute; sending again resumes and the row starts above zero |
| LR14 | Mac: copy a project of several GB from the phone and watch the bar at the end of each large file | No pause of several seconds after the last byte of each file before the next one starts (the hash is worked out while copying); the project lands and plays |
| LR15 | Pair the iPhone (this build) with the Mac by a code, then copy a project each way | Both copies work; the Mac's `link/peers.json` (in the app's data folder; look, do not edit) has a `key_id` for the phone (ADR-091) |
| LR16 | LR15, then on the Mac: Your Devices → Forget the phone while the phone is connected (for example listing the Mac) | The phone's listing fails at once; Copy Here or Send on the phone to this Mac fails ("can't reach"); pairing again with a new code works |
| LR17 | A phone paired with an earlier build (no `key_id`), then update only the Mac | Both directions keep working without pairing again |
| LR18 | LR17, then forget that phone on the Mac (no other old-way device paired) | The phone can no longer reach the Mac; `link_key` in the Mac's link folder has changed; devices paired with this build keep working |

Send back (ADR-096). Start with a Mac project copied to the phone (DL13):

| # | Step | Expected |
|---|---|---|
| SB1 | iPhone: cut the copy and change its title → Send to Device… → Send Back to <Mac> | It takes seconds even for a long recording. The Mac's Library shows one project with the phone's edit; the old one is in the Trash and opens after Put Back. Your Devices says "“<title>” was updated from <phone>. The version it replaced is in the Trash." |
| SB2 | Edit the copy on the phone again and send it back again | It replaces the Mac's project again; still one project in the Library |
| SB3 | Mac: open that project in the editor. iPhone: edit and Send Back | The phone says it is open on the Mac; the Mac's project is unchanged. Close the editor and send back again: it replaces it |
| SB4 | Mac: edit that project and close it. iPhone: Send Back without copying it again | The phone says it was added as a copy because the Mac's changed; the Library has both |
| SB5 | iPhone: Send Back to a Mac with an earlier 0.2.0 build | Nothing is sent; the phone says that Mac has an earlier simple-capture that can't replace the original, and sending a copy still works |

Phone projects arrive on the desktop by other routes too (D5, all three OSes):

| # | Step | Expected |
|---|---|---|
| PH0 | Open a project pulled in DL4; cut a part, add text; export it as WebM, then as GIF | Both exports play (WebM in a browser, GIF in a browser); the phone-made tracks look upright and in sync |
| PH1 | Copy a phone project folder (`… .sc`) to the Mac another way (AirDrop the folder from Files, or a USB drive) → Library → Add from folder… → pick it | It lands in the Library with its title and plays |
| PH2 | Add from folder… with the same folder again | "Already on this Mac"; no second copy |
| PH3 | Copy a phone project folder, delete one file from its `tracks` folder, then Add from folder… | "This recording is missing files: tracks/…"; nothing lands |
| PH4 | Windows or Linux: copy a phone `.sc` folder to the PC (USB or a shared folder) → Library → Add from folder… → open it → export MP4 | It lands, opens, plays and exports; no Copy with Your Devices… button on Windows or Linux |

## 10j. Captions (D7, owner)

Captions on the Mac (docs/IOS_PLAN.md D7.3 and G.7, ADR-079). Run them on the locally built
signed bundle (`scripts/local-bundle.sh`) on macOS 26 or later; CP8 also needs a Mac on macOS 14
or 15 (or a Windows or Linux PC) and an iPhone or iPad with the M10 build. Needs: a recording of
about a minute with you speaking into the microphone (two or three sentences, a pause, two more),
and Activity Monitor open on the Network tab. Write any prompt in §12.

| # | Step | Expected |
|---|---|---|
| CP0 | Open the recording in the editor → Captions… | The panel says recognition runs on this Mac; the Language menu lists languages, the installed ones with "(on this Mac)", and defaults to your Mac's language. Nothing downloads and no prompt appears just from opening it; `sc-companion` runs only for a moment |
| CP1 | Pick a language without "(on this Mac)" (or your own, the first time) | "The speech model for … isn’t on this Mac yet. Apple provides it; your recording stays here." and Download from Apple; Generate Captions is disabled. Press Download from Apple: "Downloading from Apple… N %" counts up, then the language shows "(on this Mac)" and Generate Captions is enabled |
| CP2 | Turn Wi-Fi off. Generate Captions | "Reading the sound…", "Recognizing speech on this Mac…", then "Made N captions."; white text on dark lines at the bottom centre, each word appearing as it is spoken; the timeline shows them as text items. Activity Monitor shows no network traffic from simple-capture or `sc-companion`. The project's `thumbs` folder holds `transcript-v1-mic-<language>.json` and no `speech-mic.wav`. Turn Wi-Fi back on |
| CP3 | ⌘Z once, then ⇧⌘Z | One undo takes away every caption (other text stays as it was); redo brings them all back |
| CP4 | Select a caption; in the Text inspector fix a word and change its colour; reopen Captions… | The fix and the colour stay; the panel still counts the same captions (the edited one is still a caption). Generate Again (hint "Replaces the current captions") replaces them, edits included |
| CP5 | Cut the first sentence out of the timeline; then drag a later clip before an earlier one; reopen Captions… | After the cut the captions of the cut words are gone and the rest moved with the video. After the reorder: "You changed the clips since these captions were made." and Regenerate; Regenerate places them again at once (no "Recognizing…": the saved transcript is used) and they match the speech |
| CP6 | Export MP4, then GIF | The captions are in both exports, in step with the speech |
| CP7 | Remove Captions; then ⌘Z. Then open a recording with no microphone or system sound → Captions… | "Removed N captions."; other text stays; ⌘Z brings the captions back. The silent recording says "This recording has no sound to caption." |
| CP8 | Copy a project captioned on the iPhone or iPad to this Mac (DL4), open it → Captions…; cut a clip → Regenerate. Then on macOS 14 or 15 open any recording → Captions…; on Windows or Linux open the same phone project | The Mac shows the phone's captions ("N captions.", the phone's language) and regenerates them (recognizing again if no transcript came with the project). macOS 14/15: "Captions need macOS 26 or later." and no Generate. Windows/Linux: no Captions… button; the phone's captions still show, play and export as text |

Captions for new recordings by themselves (ADR-098), on the same bundle and macOS 26 or later:

| # | Step | Expected |
|---|---|---|
| AC1 | Panel → When Recording Stops → Caption new recordings: choose a language that is on this Mac. Record 30 s of speech with "Open Editor" | The editor opens at once with "Making captions…"; then "Made N captions." and the captions are on the timeline. One ⌘Z takes them all away |
| AC2 | Choose a language marked "(download from Apple)" | The model downloads with a percentage and the menu is off meanwhile; it then stays on that language. With Wi-Fi off the line below says why it failed and the menu goes back |
| AC3 | "Show Summary", record speech, rename the recording in the summary while it says "Making captions…" | "Made N captions."; opened from the Library under its new name, the recording has them |
| AC4 | "Export", record speech; then record 10 s of silence | The first video has the captions in it. The silent recording gets none and says nothing about captions |
| AC5 | Record with a phone as the microphone (DC6 in the Capture section); then set the menu to Off and record again | The first is captioned from the phone's sound after it arrives; the second gets no captions |

Captions in vertical video (ADR-104), on any captioned recording:

| # | Step | Expected |
|---|---|---|
| CV1 | Frame tab → 9:16 on a recording with captions nobody has changed | The captions become short lines a little above the lower third and slightly left of centre; ⌘Z brings the old frame and the old lines back in one step |
| CV2 | Move one caption and reword another, then change the frame to 9:16 and back to Original | The moved one stays where you put it; the reworded one keeps its words and moves with the rest |
| CV3 | Export with TikTok, Instagram Reels and YouTube Shorts from a 60 fps recording; look at the video as a draft in TikTok, Instagram and YouTube | The video is 60 fps; no caption is under a button or the description |

## 10k. One look with the phone (ADR-087)

The Mac follows the iPhone and iPad app's order and names (iOS ADR-072). Open a recording with
screen, camera and mic in the editor; have a text field ready (a text item's content box in the
Text tab).

| # | Step | Expected |
|---|---|---|
| UX1 | Look at the inspector tabs | Clip, Text, Blur, Zoom, Camera, Frame, Audio (Blur added by ADR-092, Zoom by ADR-099) |
| UX2 | Look at the timeline; add text (T) and a blur box (B) | Lanes top to bottom: Text, Zoom (once there is one), Blur, Screen, Camera; the chain button still sits between Screen and Camera; dragging and trimming text, blur and clips works in every lane |
| UX3 | Look at the timeline toolbar | Text and Blur have line icons (an "Aa" and a grid), not a typed T or ▦; VoiceOver reads "Text" and "Blur" |
| UX4 | Library: the Your Devices… button; open it | A laptop-and-phone icon on the button, the sheet's title and its empty state |
| UX5 | Library with a damaged project (killtest) | Its badge is red "Damaged"; Recovered stays orange, Recording red, Can't Open grey |
| UX6 | With the editor in front, open the Playback and Timeline menus | Playback: Play or Pause (Space), Play Backward (J), Stop (K), Play Forward (L), Back One Frame (←), Forward One Frame (→), Back One Second (⇧←), Forward One Second (⇧→), Previous Cut (↑), Next Cut (↓), Previous Marker (;), Next Marker ('), Go to Start (↖), Go to End (↘). Timeline: Split at Playhead (S), Hold Frame (H), Delete (⌫), Mark In (I), Mark Out (O), Clear Selection (⎋), Add Text (T), Add Blur Box (B), Add Zoom (Z), Draw on the Screen (D), Zoom In (⌘=), Zoom Out (⌘-), Snapping (N), Export… (⌘E) |
| UX7 | Choose a few items from the menus (Play or Pause, Split at Playhead, Add Text, Zoom In, Export…) | Each does what its key does |
| UX8 | Click into the text item's content box and type "Jokes, stop! ←" with Space, J, K, L, S, H, I, O, T, B, Z, N, ⌫ and the arrows | Every key types or moves the caret in the field; nothing plays, splits or adds; Escape leaves the field |
| UX9 | Click the preview (no field focused) and press Space, S, T, ← | The editor plays, splits, adds text and steps a frame, as before |
| UX10 | Bring the Library or the recorder panel to the front; open Playback | Its items are greyed out |

## 10l. Import Video and blur boxes on the Mac (ADR-092)

Have a few clips ready: a portrait iPhone video (Photos › Export Unmodified Original), an HDR
(Dolby Vision) iPhone clip, a landscape MP4 with sound, a silent M4V, and a large 4K or 8K file.

| # | Step | Expected |
|---|---|---|
| IV1 | Library › Import Video…, choose the portrait iPhone clip | A strip says "Preparing “name”… n%" with a bar and Cancel; the new project appears selected, titled with the file's name |
| IV2 | Edit it and play | Upright (not sideways), the same length as the clip, picture and sound in step |
| IV3 | File › Import Video… (⌘I) with the editor in front; choose the HDR clip | The Library comes forward and imports it; colours look normal, not washed out or blown out |
| IV4 | Drag the MP4, the M4V and a `.sc` project from Finder onto the Library together | A dashed "Drop to add to the Library" frame while dragging; the project is added at once, the videos import one after the other ("1 more waiting"); the silent M4V has no sound track |
| IV5 | Start importing the large file, then Cancel | The strip goes away; no new project, nothing left in the Library folder's `.sc-incoming` |
| IV6 | Import a `.txt` renamed to `.mov` | "“name”: This video can't be read. …" and no project |
| IV7 | The original files | Still where they were, unchanged |
| BB1 | Editor › Blur tab, Add Box | A "Blur box" is selected at the playhead; the tab shows Look, Shows <start> – <end>, the Blur lane hint and Delete Box |
| BB2 | Draw Box, then drag across the preview | A dashed rectangle follows the drag; on release a box covers exactly that area and Draw Box turns off |
| BB3 | Draw Box, then Escape; Draw Box again and click without dragging | Escape cancels; a click adds nothing and drawing stays on |
| BB4 | Look › Black | The preview's box turns black; the list row says "Black box" |
| BB5 | ‹ All Boxes, then click a row | Boxes listed by start time with their time on the timeline; clicking one selects it, opens it in the tab and moves the playhead into it |
| BB6 | Select a box on the preview or the Blur lane, or press B | The inspector switches to the Blur tab with that box |
| BB7 | Delete Box; then check the tab in light and dark mode and with the keyboard alone | The box is gone; every control is reachable and readable |

## 10m. Zooms and the frame around the screen (ADR-099)

Record the whole screen for a minute: click a few buttons close together, wait five seconds, click in
another corner, then stop.

| # | Step | Expected |
|---|---|---|
| ZF1 | Editor › Zoom tab, Zoom to Clicks; play | Zooms appear on the Zoom lane around the clicks. The picture glides in just before the first click, stays while you click near it and glides out; the click that stopped the recording has none. One ⌘Z takes them all away |
| ZF2 | Put the playhead where there is no zoom and press Z; drag the picture in the preview | A zoom is selected; the picture follows the pointer like a map and stops at its edges |
| ZF3 | Change Size, and drag the frame on the small picture under Shows | The preview follows at once; each drag is one undo step |
| ZF4 | Drag the zoom's end onto the next zoom; play across | They touch and never overlap; the view moves straight from one place to the other |
| ZF5 | Add a blur box on something the zoom shows; play | The box stays on it while the picture moves, in the preview and in an export |
| ZF6 | Change one of the made zooms, then Redo Zoom to Clicks | The changed zoom stays; the others are made again |
| ZF7 | Frame tab: choose a gradient, then Space around, Round corners and Shadow; export at 1080p and at 720p | The screen sits in the gradient with round corners and a soft shadow; both exports look like the preview |
| ZF8 | Recorder panel: Background… set the same three; When Recording Stops: turn on Zoom to the clicks; record with clicks | The Preview window shows the frame before recording; the new recording opens with the frame and the zooms |
| ZF9 | On Linux: record and open the editor | Zoom to Clicks is greyed out and says no clicks were kept; Add Zoom works. The recorder has no "Zoom to the clicks" switch |

## 10n. Arrows, boxes and highlights (ADR-100)

| # | Step | Expected |
|---|---|---|
| DR1 | In the editor press D, then drag on the preview | The Draw tab opens and the pointer becomes a cross; an arrow appears from where the drag began to where it ended, and is selected |
| DR2 | Choose Box, then Highlight, and draw one of each | The box has round corners; the highlight tints what is under it and it stays readable |
| DR3 | Drag a drawing, then one of its handles; ⌘Z twice | It follows the pointer and stays on the picture; each drag is one undo step |
| DR4 | Change the color and the thickness, then draw another of the same kind | The preview follows at once; the new one has the same color and thickness |
| DR5 | Drag its ends on the Draw lane; cut a piece out before it; play | It shows for that time, fades in and out, and stays on what it marks |
| DR6 | Add a zoom over it; play and export | It moves and grows with the picture and never covers the space around the screen |
| DR7 | Select it and press Delete; press D, then Escape | It is gone; drawing is switched off and nothing is added |

## 10o. iCloud (ADR-101)

IC1 to IC6 use a plain folder in place of iCloud: quit simple-capture, then
`mkdir -p /tmp/sc-cloud && SC_ICLOUD_DIR=/tmp/sc-cloud just run`. IC7 to IC9 need builds signed for
iCloud (RELEASING.md, "Turning on iCloud") and a Mac and an iPhone on the same Apple Account.

| # | Step | Expected |
|---|---|---|
| IC1 | Start the app without `SC_ICLOUD_DIR` in a build not signed for iCloud; open the Library | There is no iCloud… button and no Copy to iCloud |
| IC2 | With the folder: Library › iCloud… | It says what is copied and where, and is off; nothing is in the folder yet |
| IC3 | Turn On; close; select a recording; Copy to iCloud | The copy shows progress, then the recording is in the list with its size |
| IC4 | Move the recording to the Trash; iCloud… › Copy Here | It is in the Library again and plays; the list and the folder's `Outbox` are empty |
| IC5 | Copy one again, delete one file under `Outbox/…/files`, move the original to the Trash, Copy Here | It says what is wrong; the Library gets nothing |
| IC6 | Turn Off, then on again | The list comes back; turning off deletes nothing |
| IC7 | On the iPhone turn iCloud on and copy a recording; on the Mac open iCloud… on another network | It appears with the iPhone's name; Copy Here downloads it with progress, and it opens and plays |
| IC8 | The other way: copy from the Mac, add on the iPhone | The same; the copy leaves iCloud on both |
| IC9 | Do IC7 with the DMG build and with the App Store build; sign out of iCloud and open iCloud… | Both see the same copies; signed out, it says so and offers nothing else |

## 10p. Hold a frame (ADR-105)

| # | Do | Expect |
|---|---|---|
| HF1 | Put the playhead in a moving part and press H | A "Held" clip of 2 seconds appears, selected; the picture stays still and silent for 2 seconds, then the recording goes on from the same place |
| HF2 | Drag its right edge; type another length in the Clip tab | It gets longer or shorter and everything after it moves along; text after it stays with its picture |
| HF3 | Press H again on it | It lasts 2 seconds longer; there is still one held frame |
| HF4 | Unlink the camera, then press H somewhere else | Screen and camera stand still together and stay in step after it |
| HF5 | Add a blur box and a zoom across a held frame | Each shows as one bar across it and covers the still picture |
| HF6 | Export and watch it | Same as the preview |

## 10q. Voice-over (ADR-106)

| # | Do | Expect |
|---|---|---|
| VO1 | Put the playhead a few seconds in, press Record Voice…, pick a microphone, Record, talk, Stop | A countdown, then the video plays silently; a "Voice-over" bar with your voice's shape appears where the playhead was |
| VO2 | Play it | Your words match the moment you said them; the video's own sound is still there |
| VO3 | Drag the bar, drag each end, split it with S, delete one half, undo everything | Each does what it says; an end stops where the recording does |
| VO4 | Cut a piece of the screen in the middle of the voice-over, then hold a frame before it | The voice-over stays whole; it moves with the picture it starts on |
| VO5 | Audio tab: change its volume, turn it off and on | Only the voice-over changes |
| VO6 | Unplug the microphone while recording | The take ends with a notice, and what was said is on the timeline |
| VO7 | Quit while recording a voice-over, open the project again | The editor offers to add it |
| VO8 | Remove Silences on a part you talked over | That part stays |
| VO9 | Export and listen | Same as the preview |

## 10r. Even loudness and less noise (ADR-107)

| # | Do | Expect |
|---|---|---|
| EL1 | Record yourself close to the microphone, then from across the room; turn on Even loudness | "Listening…" for a moment, then both parts are equally loud; pauses are not noisier than before |
| EL2 | Record next to a fan or a loud laptop; turn on Less noise | The fan is much quieter; your voice sounds the same, without tinkling |
| EL3 | Turn both off and on again; undo | At once this time; undo puts the switch back |
| EL4 | Start playing in the middle, then from the beginning | The same place sounds the same |
| EL5 | Export and listen | Same as the preview |

## 10s. Speaker notes (ADR-108)

| # | Do | Expect |
|---|---|---|
| SN1 | Recorder panel, Speaker notes, Show or Hide | The window opens at the top centre of the screen; you can type in it |
| SN2 | Paste a page of text and record the whole screen for 20 seconds with "Start with the recording" on | The text scrolls from the top when the recording starts; pausing stops it; the window is not in the recording (Linux: it is, and the window says so) |
| SN3 | Scroll by hand while it scrolls, change the speed and size | It goes on from where you left it |
| SN4 | Hide and show it from the recording bar; quit and open the app | The notes are still there |

## 10t. Keyboard shortcuts shown by hand

| # | Do | Expect |
|---|---|---|
| KS1 | Editor, Text tab, Add Shortcut, then press a shortcut with two modifiers | It shows at the playhead as keys, in the order the system writes them; it moves, restyles and exports like text |
| KS2 | Add Shortcut, then Cancel, or click elsewhere | Nothing is added |

## 10u. Keyboard shortcuts recorded (ADR-109)

| # | Do | Expect |
|---|---|---|
| KR1 | macOS: in the recorder, turn on Show keyboard shortcuts | macOS asks for Input Monitoring only now; until it is allowed, a line under the switch says so and Open Settings opens the right page |
| KR2 | Record: press ⌘C, ⌘V twice, type a sentence, type in a password field, press ⌃→, then stop with the app's own shortcut | The editor has ⌘C, "⌘V ×2" and ⌃→ where they were pressed; nothing that was typed; not the app's own shortcut |
| KR3 | Use a keyboard layout other than US, for example French, and record ⌘A | It says ⌘A, the letter on that layout |
| KR4 | Turn the permission off in System Settings and record | The recording works, without shortcuts |
| KR5 | Windows: record Ctrl+S, Alt+Tab, Win+E, and type € with AltGr | Three shortcuts, and nothing for € |

## 10v. The screen above the camera (ADR-110)

| # | Do | Expect |
|---|---|---|
| SA1 | Editor, a recording with a camera, Frame, 9:16, Screen above camera | The screen is in the upper half and the camera fills the lower half, unstretched; Screen height moves the border |
| SA2 | Add a zoom, a blur box and an arrow; choose Fill | All stay on what they mark, inside the upper part |
| SA3 | Camera tab | Zoom, Mirror and Keep change the lower part; there is no shape, size or position |
| SA4 | Hide the camera with a keyframe halfway | From there the screen has the whole frame |
| SA5 | Choose 16:9, then 9:16 again; export | The bubble in 16:9, the two halves in 9:16, and the export looks the same as the preview |

## 10w. Markers and chapters (ADR-111)

| # | Do | Expect |
|---|---|---|
| MC1 | Editor, press M at a few places and type a name each time | A flag at each; Return leaves the name field; undo takes the last change back |
| MC2 | Cut out a part before a marker | The flag and its time in the panel move with the video |
| MC3 | Copy Chapters, paste into a text editor | One line per named marker, the first at 0:00 |
| MC4 | Reopen the project | The names are still there |

## 10x. Export a part, save a frame (ADR-112)

| # | Do | Expect |
|---|---|---|
| EP1 | Mark a part with I and O, ⌘E, choose the part, Export | The file starts and ends where you marked, with sound |
| EP2 | Do it with a GIF | The same part |
| EP3 | Press F | A bar names the PNG, with Show in Finder, Share, Copy and Open; the picture is what the preview shows, full size |
| EP4 | App Store build, a folder outside Movies chosen in the export sheet, press F | The picture is saved there |

## 10y. Find text to hide (ADR-113)

| # | Do | Expect |
|---|---|---|
| FT1 | Record a page with an email address and a made-up card number (4111 1111 1111 1111), scroll it, then Blur › Find Text to Hide… | A bar moves; both are listed, with a time |
| FT2 | Click a row | The preview goes there, with an orange frame on the text |
| FT3 | Untick one, Hide | The other is blurred wherever it stands still; one undo takes all boxes away |
| FT4 | Close the panel while it looks | It stops at once, and can be started again |
| FT5 | The same on Windows | As above, or no button when Windows has no text recognition for your languages |

## 10z. Which copy is newer (ADR-114)

Needs a paired iPhone or iPad with the same version.

| # | Do | Expect |
|---|---|---|
| NC1 | Copy a project from the phone, change it on the phone, open Your Devices on the Mac | "Changed later than the copy in your Library" under it |
| NC2 | Change the Mac's copy too, and look again | "This and the copy in your Library were each changed" |
| NC3 | With the project open in the phone's editor, continue it from the Mac's Dock | The Mac's copy opens; the status line says the phone's was changed later, with Copy It Here |
| NC4 | Copy It Here | The phone's version is added and opens; the first copy is still in the Library |
| NC5 | The same with a phone on 0.1 | No word about newer or older, and copying works as before |

## 10aa. Duplicates and earlier versions (ADR-115)

| # | Do | Expect |
|---|---|---|
| DV1 | Select a recording, Duplicate | "<title> copy" appears beside it at once, selected, with all its edits |
| DV2 | Edit the copy | The original doesn't change |
| DV3 | Cut a new recording, close the editor, open it again, click the clock | The recording as it was made is listed |
| DV4 | Restore it, then undo | The cuts go, then come back |
| DV5 | Restore it, close the editor, open it, click the clock | The version with the cuts is listed and can be restored |

## 10ab. Change the pointer later (ADR-116)

| # | Do | Expect |
|---|---|---|
| PT1 | Turn on Change the pointer later, record the screen: move over links and text, click, open the editor | The pointer looks and moves as it did, with its hand and text beam, and goes under the camera |
| PT2 | Frame tab: Size 3×, Smooth movement, Hide while it rests, Clicks: Ring, then Press | Each shows at once, and the pointer is on its target at every click |
| PT3 | Record a window, drag it across the screen while recording, then click in it | The pointer stays on what it pointed at |
| PT4 | Export PT2 and look at it | The same as the preview |
| PT5 | Turn it off, record | The pointer is in the picture and the Frame tab has no Pointer section |
| PT6 | Windows: PT1, PT2 and an I-beam over text | As on the Mac |
| PT7 | GNOME and KDE: turn it on, pick the screen again, record, open Zoom › Zoom to Pointer | The pointer shows, and zooms go to where it stopped |

## 10ac. Another microphone or camera while recording (ADR-117)

| # | Do | Expect |
|---|---|---|
| SD1 | Record with the built-in microphone and camera. Switch button: choose another microphone, then another camera, talking all the while | Each takes over within about a second; the preview shows the new camera |
| SD2 | Stop, open the editor | One microphone and one camera lane, no noise or hole at the changes, lips and sound together before and after |
| SD3 | Record with AirPods or a USB microphone, unplug it, choose the built-in one | The bar says it was disconnected; the sound is silent in between and then goes on |
| SD4 | Record without a camera, open the Switch window | Only the microphone can be changed |
| SD5 | Windows and Linux: SD1 and SD2 | As on the Mac |

## 10ad. What the second review changed (ADR-119)

| # | Do | Expect |
|---|---|---|
| SV1 | Play music, record a display with system audio, and after 10 s switch the output from the speakers to headphones (or back). Stop 10 s later | The music is in the whole recording, with at most a short gap at the switch. No notice. On Windows too |
| SV2 | With an audio interface of three or more inputs, put the microphone on input 3 and record | Your voice is in the recording, in the middle, at a normal level |
| SV3 | Start exporting a long recording and cancel it | It ends at once; no `ffmpeg` is left in Activity Monitor |
| SV4 | In the editor open each panel and sheet with the keyboard, move through it with Tab and close it with Escape | It has the keyboard while it is open. Afterwards Space plays and the arrows step again |
| SV5 | Record with the phone as camera, open the recording in the editor before the phone's video has arrived, wait for the Reload banner, then close the editor instead | The phone's video is merged after the window closes. Opening the recording again shows it |
| SV6 | While a phone copies several GB to this Mac, open Your Devices, list another device and rename a recording | Everything answers at once, and the copy lands |

## 10ae. Export shortcuts (ADR-120)

| # | Do | Expect |
|---|---|---|
| SO1 | A 16:9 project, Export: choose TikTok, Instagram Reels and YouTube Shorts in turn | Frame says 9:16, the estimate says 1080 × 1920, and a line says the project stays 16:9. The preview behind the sheet does not change. Change the Project Too makes the line go at once |
| SO2 | Choose YouTube after TikTok | Frame goes back to "As in the Project", and the size is the recording's own |
| SO3 | TikTok, Export, and open the file | 1080 × 1920, captions where the vertical frame puts them, sharp text also from a small window |
| SO4 | YouTube Shorts with a video over 3 minutes; Instagram Reels with the same one | Each says what that app does with it; Export still works |
| SO5 | Post one export to each app as a draft | It is accepted, and is not cropped or given bars |

## 10af. Pictures (ADR-121)

| # | Do | Expect |
|---|---|---|
| PC1 | Press P and choose a PNG logo with a transparent background, then a JPEG from an iPhone taken upright | Both appear at the playhead, upright, the logo without a box around it |
| PC2 | Drag it, its corners and its turning handle on the preview; use Position, Opacity, Corners and Fade | It follows at once; undo takes back one step for each drag |
| PC3 | Drag its ends on the Picture lane; Whole Video; Bring to Front and Send to Back with two that overlap | It shows exactly then; the one in front is on top; text is always above both |
| PC4 | Drop a picture from Finder on the editor | The same as Add Picture… |
| PC5 | Export and compare a frame with the preview | The same |
| PC6 | Delete the file in the project's `assets` folder and open the project | It opens, without the picture |

## 10ag. Music (ADR-122)

| # | Do | Expect |
|---|---|---|
| MU1 | Audio tab, Add Music…: an MP3, an M4A, a WAV and a FLAC, on each system | Each plays from the playhead, with its name on the Music lane |
| MU2 | Music under a recording with your voice, Quieter while someone speaks on | It goes down just before you speak and comes back after, without pumping between words |
| MU3 | A short loop and Repeat to the End | It plays on without a click between the copies, and fades out at the end of the video |
| MU4 | Fade in, Fade out, Split at Playhead, volume and mute; export | The export sounds like the preview |

## 10ah. Transitions and fades (ADR-123)

| # | Do | Expect |
|---|---|---|
| TR1 | Split a video, delete a piece, select the clip after the cut and try each transition at 0.5 s and 2 s | The picture changes over around the cut; nothing on the timeline moves; the sound is cut as before |
| TR2 | Apply to All Cuts, then undo | One step |
| TR3 | Whole Video: fade in and out, 1 s each; export | Black and silent at the very start and end, the same in the export |
| TR4 | Play over several transitions in a 4K recording with a camera | It plays without stalling |

## 10ai. Joining recordings (ADR-124)

| # | Do | Expect |
|---|---|---|
| JR1 | Join a Recording…, one with a camera, zooms and text, Everything, At the End | The video is longer; the second part has its edits, its own camera and its own pointer; lips match; the clip says which recording it is from |
| JR2 | Join another at the playhead in the middle of a clip, then undo and redo | The clip is split around it; one step |
| JR3 | Only the Screen, Only the Camera, Only the Sound of a recording | As the sheet says under each |
| JR4 | A phone recording into a Mac one | The frame stays the Mac one's; the phone's picture is inside it, whole |
| JR5 | Captions, Zoom to Clicks and Remove Silences after joining | They cover both parts |
| JR6 | Send the joined project to the phone and back | The same on both |

## 10aj. Separate files (ADR-125)

| # | Do | Expect |
|---|---|---|
| SF1 | Export, MP4, Separate Files, of a project with a camera, a mic, system audio, a voice-over and music | A folder with Screen, Camera and one WAV for each sound, all equally long |
| SF2 | Put all of them at 0 in another editor | Picture and sound match, with your cuts |
| SF3 | Cancel halfway | The folder is gone |

## 10ak. Crop, turn, filters and colour (ADR-126)

| # | Do | Expect |
|---|---|---|
| CL1 | Select a clip, Clip tab, Crop and Turn: cut off the browser bar, straighten, turn, mirror | The preview follows; blur boxes, arrows and zooms stay on what they mark |
| CL2 | Filters and Colour: each filter, its strength, each slider; Use on All Clips; undo | It follows without stalling; one undo step for each drag |
| CL3 | The Camera tab's own turn and filters | Only the camera changes |
| CL4 | Export and compare a frame with the preview | The same colours |

## 10al. Backwards and speed curves (ADR-127)

| # | Do | Expect |
|---|---|---|
| RV1 | Play Backwards on a clip with movement and speech, on a 4K recording too | Picture and sound run backwards together; it plays without long stalls |
| RV2 | Speed Curve: each ready-made one, then move, add and remove points | The clip keeps its place; speech keeps its pitch; lips stay in time |
| RV3 | Split a clip with a curve; set an ordinary speed on one half | Both halves play as before the split; the other half loses its curve |

## 10am. Green screen (ADR-128)

| # | Do | Expect |
|---|---|---|
| GS1 | Mac: Camera tab, Green Screen, People, with yourself in the picture; each of the four backgrounds | You stay whole, hair included; hands and a chair may flicker at the edge, and the export's edge is finer |
| GS2 | In front of a coloured wall, A Colour; Reach and Softness | The wall goes, and your edge has no coloured line |
| GS3 | Play a minute of a 1080p camera with it, on the slowest Mac at hand | It plays without stalling |
| GS4 | Open that project on Windows or Linux | The whole camera shows, and the editor says why |

## 10an. Videos over the video (ADR-129)

| # | Do | Expect |
|---|---|---|
| OV1 | Press V and choose an MP4 from a phone taken upright, with sound; Cancel once halfway | It is added upright at the playhead with its sound; after Cancel nothing is left |
| OV2 | Trim its start, move it, split it with S, change its speed | Picture and sound stay together |
| OV3 | Its volume in the Audio tab; crop, filters and green screen on it; export | The export is like the preview |

## 10ao. Movement (ADR-130)

| # | Do | Expect |
|---|---|---|
| MV1 | Select a text, Movement, each ready-made move | It moves as named; dots on its bar show the keyframes |
| MV2 | A picture: add a keyframe, go on two seconds, drag it and turn it | It goes there by itself; Smooth, Even and Jump differ |
| MV3 | Trim the start of a moving item | What is left moves as before |

## 10ap. Voice effects and sound effects (ADR-131)

| # | Do | Expect |
|---|---|---|
| VE1 | Audio tab, each of the ten voices on your own speech | Each sounds like its name and stays understandable (Underwater and Helium least); no clicks, and in time with your lips |
| VE2 | Press X, listen to all twenty effects, add some | Each is what its name says and not much louder than speech |
| VE3 | A sound at 0.5× and 2× | The same pitch; its bar has the new length |

## 10aq. Caption looks (ADR-132)

| # | Do | Expect |
|---|---|---|
| CS1 | Captions…, each of the nine looks, playing | The word you hear is the one that stands out, also after a cut and at 2× |
| CS2 | Style one caption in the Text tab, Use for All Captions, Generate Again | All have it, also the new ones |

## 10ar. Cover picture (ADR-133)

| # | Do | Expect |
|---|---|---|
| CO1 | Export sheet, Frame at Playhead; export an MP4; look at it in Finder and QuickTime Player | Finder shows the cover; the video plays from its real first frame |
| CO2 | A picture as the cover, "Also save the cover as a picture" | A JPEG lies beside the video |
| CO3 | Upload the JPEG as the cover on TikTok, Instagram or YouTube | It is accepted |

## 10as. Stickers and emoji (ADR-134)

| # | Do | Expect |
|---|---|---|
| ST1 | Press E, search "fire", add it, then a sticker from each group | They appear at the playhead, sharp when made large |
| ST2 | Send the project to an iPhone and back | The same stickers on both |

## 10at. Text to speech (ADR-135)

| # | Do | Expect |
|---|---|---|
| TS1 | Press R, type three sentences, Listen | Each sentence plays, the line under the text says which; Stop stops at once; the next one follows without a long wait |
| TS2 | Other voices, 0.8× and 1.4× | They differ clearly; faster and slower keep their pitch and stay understandable |
| TS3 | A name or a made-up word; click it below the text and type how it sounds; Listen | It is said the new way |
| TS4 | Add at Playhead with "Make captions from the text" | A bar for each sentence under Voice, and a caption for each, in step with the voice |
| TS5 | Click a bar, click a word, move the playhead to where something happens on the screen, "Say … at Playhead" | The word is heard exactly there; what comes before it stays before it |
| TS6 | Move the playhead a little past or before the end of a sentence, End at Playhead | It ends there, slightly faster or slower, with the same pitch |
| TS7 | Three markers, then add speech with "Start each sentence at a marker" | Each sentence starts at its marker |
| TS8 | Change Text or Voice…, change one sentence | The others keep their places; the captions follow |
| TS9 | Speech longer than the video | The app says by how much, and what helps |
| TS10 | Copy the project to a phone and back; open a copy of it in version 0.1.x | The speech plays the same, and its text can be changed on both; 0.1.x opens it and leaves the speech out, like every voice-over |

## 11. Results log

Copy this table into the M1 review notes (or STATUS) with one line per step run.

| ID | Date | macOS / Mac | Result (PASS / FAIL / SKIP) | Notes (frame times, numbers, error text) |
|---|---|---|---|---|
| L1 | | | | |
| … | | | | |

Steps: L1–L4, S1–S13, W1–W6, P1–P7, E1–E4, H1–H8, K1–K2, C1 (three clap offsets in ms), O1 (paste
the soak summary), B0–B7, M1–M7, AS0–AS16 (store build), DL0–DL15 and PH0–PH4 (gate D6), CP0–CP8 (gate D7).

## 12. Prompt log

Every Screen Recording, Camera, Microphone, system-audio or Local Network prompt, reminder or alert
seen, with the path that led to it.

| Date | App (dev host / release bundle / TestFlight) | Path (what you clicked, step ID) | Prompt or alert (exact wording) | Your answer | Notes |
|---|---|---|---|---|---|
| | | | | | |

Under the dev host (§1–§9) this table should stay empty.

---

## 13. Windows and Linux

Installers come from the `package` workflow's artifacts (Actions → package → the run →
`simple-capture-windows-x86_64` or `simple-capture-linux-x86_64`). Nothing here has been tried
on a real Windows desktop yet (ADR-048). Linux was tried on a real GNOME 50 desktop on 2026-11-27,
before the branch was rebased onto v0.1.1; KDE Plasma only in a headless session.

### Windows (10 2004 or later; 11 removes the yellow capture border)
| # | Step | Expected |
|---|---|---|
| WN1 | Install the NSIS setup (per user) and start simple-capture | A tray icon; the recorder panel opens from it |
| WN2 | Run the self-test from About → Diagnostics | Encoders list `h264_mf` or a GPU encoder; the 2 s real capture passes |
| WN3 | Record the main display 20 s with mic and system audio playing | The editor opens; picture and sound play in step |
| WN4 | Record a window, resize it while recording | The recording letterboxes the window instead of stretching |
| WN5 | Record a region, then an app | Only the region / the app's windows' area is in the video |
| WN6 | Our panel and bar during a recording | Not in the video (excluded from capture) |
| WN7 | Camera on | The camera records; unplugging it shows "Camera disconnected" and recording goes on |
| WN8 | Export MP4, WebM and GIF | Each plays (Films & TV, a browser) |
| WN9 | Settings → Privacy → Camera off for desktop apps, then reopen | The app shows the camera as denied and links to the setting |

### Linux (Ubuntu 24.04 or similar with PipeWire and xdg-desktop-portal)
| # | Step | Expected |
|---|---|---|
| LX1 | Install the .deb (or run the AppImage) | The app starts; a tray icon (needs an AppIndicator host on GNOME) |
| LX2 | Panel → Choose Screen or Window… | The system's share dialog; after choosing, the panel says it will record your choice |
| LX3 | Record 20 s with mic and system audio | Our windows hide while recording; the editor opens afterwards; sound in step |
| LX4 | Camera (a webcam that offers YUYV) | Records; an MJPEG-only camera says so |
| LX5 | Self-test | Encoders list `libx264`; the real-capture step says it is skipped on Linux |
| LX6 | Export MP4 and GIF; Move to Trash from the Library | Files play; the project is in the Trash |

## 14. Release pass for 0.2.0 (owner)

The shortest set of steps that decides whether 0.2.0 ships. The IDs point at the full rows above.
Build once with `scripts/local-bundle.sh`, quit every other simple-capture, open the bundle it
prints, and use an iPhone or iPad with the current iOS build on the same Wi-Fi. A failure in A or B
holds the release; one in C, D or E can be fixed later or left out of the notes.

**A. The Mac app itself**

| # | Do | IDs |
|---|---|---|
| RP1 | Open the bundle over your 0.1.1 settings and Library. Your recordings are all listed, and one opens and plays | AS1 |
| RP2 | Record a display for 20 s with camera, mic and system audio, pausing once and typing in TextEdit after each click on the bar | AS4, AS7 |
| RP3 | In that recording: split, move text, draw a blur box, undo and redo, then export an MP4 and play it | BB2, AS8 |
| RP4 | Import a portrait iPhone video and an HDR one: upright, normal colours, sound in step | IV1–IV3 |
| RP5 | Record Camera… over a stretch of the video, then export it: lips match and only one voice plays | CT1–CT6, CT11 |
| RP6 | Captions with Wi-Fi off, after downloading the language once | CP0–CP3, CP6 |

**B. With the iPhone or iPad (gate D6, and the Capture gate)**

| # | Do | IDs |
|---|---|---|
| RP7 | Allow Local Network, pair with a code, copy a project each way and play both | DL0, DL1, DL4, DL13 |
| RP8 | Leave the phone's app halfway through a large copy, come back: it continues and lands | DL5, DL6 |
| RP9 | Forget the phone while it is connected: it can no longer list or copy | DL10, LR16 |
| RP10 | Use the phone as the remote: start, pause, add a marker, stop | RM6 and the remote rows after it |
| RP11 | Record with the phone as camera and microphone, pausing once; clap at the start and after the pause: picture and sound meet the clap | DC1, DC3, DC4 |
| RP12 | Handoff a project from the phone to the Mac | HO1 |
| RP13 | Edit a Mac project on the phone and send it back: one project, the old one in the Trash | SB1, SB3 |

**C. Making a video for the apps people post to**

| # | Do | IDs |
|---|---|---|
| RP14 | Take a recording with speech: 9:16, music under it, a transition, a sticker that moves, a filter, the Karaoke caption look; export with the TikTok shortcut and a cover | EP1, MU1, TR1, ST1, MV1, CL2, CS1, CO1 |
| RP15 | Add text to speech over a silent recording, put one word at a click on the screen, make captions from the text, export and watch | TS1, TS4, TS5 |
| RP16 | On a Mac, replace what is behind you in the camera picture, then play and export it | GS1 |
| RP17 | Put a second video over the first, crop it, and give the first a speed curve; picture and sound stay together | OV1, OV2, RV2 |

**D. If you have a second Mac:** DL17, DL19 and DL20.

**E. Linux, on the Ubuntu GNOME machine:** install the .deb from the latest `package` run, then LX1 to LX6.
