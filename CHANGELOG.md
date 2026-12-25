# Changelog

## 0.2.0 (unreleased)

simple-capture now works with the simple-capture app for iPhone and iPad, and with your other
Macs. It still has no account and never connects to the internet: devices talk to each other
directly on your local network, encrypted, and only after you pair them.

### Your devices (Mac)
- Pair an iPhone, iPad or another Mac by typing a short code (or sending it with AirDrop), then
  copy projects and exported videos either way from Library › Your Devices. Copies resume after a
  dropped connection.
- Edit a Mac project on your iPhone or iPad and send it back: it takes the original's place, and the
  version it replaces goes to the Trash. If the Mac's project changed meanwhile, both are kept.
- While simple-capture is open, paired devices can copy with this Mac; turn off "Let Other
  Devices Copy with This Mac" to stop that. macOS asks once for Local Network access.
- Handoff: a project open in the editor on one device can be continued on the other.
- Share… sends a project or an export with AirDrop, Messages or Mail, and a `.sc` project
  received with AirDrop opens in the Library.

### Record (Mac)
- Your iPhone as a remote: start, pause and stop the recording, switch the source, and add
  markers from the phone. A new shortcut adds a marker from the Mac.
- Your iPhone or iPad as a camera or microphone for a Mac recording, kept in sync, with a live
  low-rate picture of its camera in the preview bubble. Its recording is added to the project
  after you stop.
- Speaker notes, on every system: a window to read from while you record, near the camera, that scrolls by itself. It
  is not in the recording (on Linux it is, if it's on the screen you record).

### Edit
- Add Shortcut, in the Text tab: press a keyboard shortcut and it shows at the playhead as keys.
- Captions on macOS 26 or later: speech recognized on your Mac becomes text you can edit and
  restyle, and follows your cuts. Choose a language under "Caption new recordings" and every new
  recording gets them by itself. In a 9:16 frame they are short lines placed clear of the buttons
  TikTok, Reels and Shorts draw over the video, and they move there when you change the frame.
- Record more camera takes in the editor, each cut and placed like the first. A take is kept if the
  window closes, the disk fills up or the app quits while you record: the editor offers to add it.
- Zoom in on part of the screen for a while: add a zoom at the playhead (Z), drag the picture to
  choose what it shows, or press Zoom to Clicks to follow the clicks in the recording. "Zoom to the
  clicks" in the recorder does that for every new recording (macOS and Windows).
- Record a voice-over: play the video from the playhead and talk over it, without a camera. It gets
  its own lane, where you can move, trim and split it, and its own volume. Cuts leave it whole.
- Even loudness and less noise: two switches in the Audio tab bring quiet and loud speech to the same
  level and turn down a steady hum, hiss or fan. The recording itself is not changed.
- Hold a frame: press H and the picture stays still at the playhead while you explain it. Drag its
  edge to change how long.
- Point things out with arrows, boxes and highlights: press D and drag on the preview. They stay on
  what they mark through cuts and zooms.
- Space, round corners and a shadow around the screen, over the background you chose. Set them for
  one recording under Frame, or for new ones in the recorder.
- Markers show as flags on the ruler; `;` and `'` jump between them.
- Blur boxes have their own tab: draw a box on the picture, choose Blur or Black, and find every
  box in one list.
- A look shared with the iPhone and iPad app: inspector tabs Clip, Text, Blur, Zoom, Camera, Frame
  and Audio, and the same names in the menus.

### Library
- Import Video… turns a video you already have into a project you can edit and export. You can
  also drag videos and `.sc` projects onto the Library.
- Damaged or newer projects stay in the Library instead of disappearing, and "Add from folder…"
  adds `.sc` projects from anywhere.
- When a project from a later version has something in it that this version can't show, the editor
  and the export sheet say so. This version leaves that part of the project as it is.

### Changed
- Stop is offered only once a recording has started. Until then the menu says Starting… and the
  record shortcut does nothing.
- Quick export keeps the recording's frame rate: a 60 fps recording no longer exports at 30. The
  "TikTok, Reels & Shorts" export keeps it too.

### Linux
- The last screen or window you shared is remembered: Record, the tray and the record shortcut
  start on it without the share dialog, even after a relaunch.
- Global shortcuts work on Wayland, on desktops that offer them to apps: GNOME 48 and newer, and KDE
  Plasma.
- Recordings start right away. On some desktops they could take 25 seconds or longer.
- Screens are recorded at their real resolution instead of a scaled-down one, and a window recorded
  on GNOME fills the picture instead of sitting in the corner of a black one. Without a hardware
  encoder, recordings are scaled to fit 1920×1200.
- Fixed a crash when recording on Sway and similar desktops.
- The recorder shows a preview of the screen or window you picked. The floating Preview window now
  starts off, because Linux can't keep it out of recordings.
- The microphone list shows only real microphones, names the default one and says when one is muted.
- The tray icon is visible on dark panels, and its menu stays available while you record.
- Copying an exported file no longer needs `wl-copy` or `xclip`.
- The app uses much less memory: its windows share one web process instead of running 13.
- An `.rpm` joins the `.deb` and `.AppImage`, and all three now come for arm64 as well as x86_64.
- On Linux and Windows, the floating bar has a solid background, and the editor's shortcut hints
  say Ctrl instead of ⌘.
- The Linux build is still experimental: it has been tried on a real GNOME desktop, but on KDE
  Plasma only in an automated session.

### Windows
- The Windows build is still experimental: it has been installed, and has recorded, edited and
  exported, only in an automated session on a hosted machine, not on a real desktop.

## 0.1.1 (2026-12-22)

### Changed
- The Permissions window explains each permission and says Continue instead of Allow. macOS asks
  after that, and every permission stays optional.
- Pressing Continue for Screen Recording shows only the macOS prompt. System Settings no longer
  opens on top of it; Open Settings… is there when you want it.
- Screens that need a permission say which one, with a button to the Permissions window.

### Security
- Updated the JSON library for three published advisories (RUSTSEC-2026-0649, RUSTSEC-2026-0650
  and RUSTSEC-2026-0659).
- Updated every other library and build tool to its newest compatible version, including Tauri
  2.13, the web view and tray libraries it uses, Rust 1.100.1 and, on Linux and Windows, x265 4.4,
  which fixes overflows in its ARM code.

## 0.1.0 (2026-11-27)

The first release of simple-capture: a screen recorder and editor for macOS, Windows and Linux
with no account and no network connections.

### Record
- A display, a window, an app, a region, a camera, or an iPhone or iPad plugged in by cable
  (its screen and its sound), with an optional camera bubble, the microphone and system audio.
- Every source on its own crash-safe track; a force-quit loses at most about a second, and the
  next launch recovers the take.
- Switch sources while recording; a window resized mid-take gets a new section at its new size.
- Pause, resume and restart a take; click highlights; output shapes original, 16:9, 4:3, 1:1,
  4:5 and 9:16 with a solid, gradient or image background, and Fit or Fill per section.
- A countdown before the take, which Escape, Cancel or the record shortcut cancels. Image
  backgrounds show in the live previews too.
- The recorder opens by itself on the first launch, and when simple-capture is opened again
  from Finder or Launchpad.

### Edit
- Trim, split, cut, copy, paste, reorder, speed changes with pitch kept, J/K/L shuttle,
  snapping, undo and redo, and autosave.
- Camera placement keyframes, and screen and camera tracks that can be unlinked and edited
  apart.
- Per-track volume and mute, waveforms, silence removal, and blur or black boxes.
- Text overlays: 13 bundled font families plus system fonts, colour emoji, outlines, shadows,
  glow, boxes, gradients, layer order, and in, out and loop animations.

### Export
- MP4 (H.264, HEVC, AV1), MOV (ProRes 422, H.264, HEVC), WebM (VP9, AV1, VP8), GIF and
  animated WebP.
- On a Mac, H.264 and HEVC use Apple's VideoToolbox encoders and GIFs use FFmpeg's palette.
- Windows and Linux add Best Quality encoders: x264, x265 and gifski.
- Quality presets, CRF or bitrate, or a file-size limit; destinations for email, Slack and
  Teams, YouTube, and vertical video; per-format frame rates, sizes, estimates and named presets.

### Distribution
- macOS: the DMG on GitHub Releases, Homebrew
  (`brew install --cask thtmnisamnstr/simple-capture/simple-capture`), and the Mac App Store, all the same
  sandboxed app with an LGPL-only FFmpeg. The DMG is signed with a Developer ID and notarized,
  so permissions survive updates, and opens on a drag-to-Applications window. Media keys can't
  be shortcuts on a Mac. The store and DMG copies replace each other, so use one or the other.
- In About → Licenses, the FFmpeg entry's Source code button opens the GitHub release that holds
  the helpers' source.
- Release files carry SHA256SUMS.txt and build provenance attestations
  (`gh attestation verify <file> --repo thtmnisamnstr/simple-capture`).
- Windows: one NSIS setup `.exe`, a per-user install, and no console window. Linux: `.deb` and
  `.AppImage`; the `.deb` installs its helpers as `sc-ffmpeg`, `sc-ffprobe` and `sc-gifski`, so
  they never clash with the system's.
- simple-capture checks permissions without asking; macOS asks only when you press Allow.

### Library and diagnostics
- A library of every recording with posters, Edit, Export, Show, Move to Trash, and what was
  recovered from damaged takes. Move to Trash never deletes for good: on Windows, a recording
  the Recycle Bin can't take stays where it is, with a message.
- A self-test report (`simple-capture --self-test`, or About → Diagnostics) with no recordings in
  it.

### Known limits
- The Windows installer is not code-signed, so SmartScreen asks to confirm it.
- The Windows and Linux builds are experimental: they pass CI but have not been tried on a real
  desktop yet.
- Linux records what the system's share dialog picks (displays and windows), and hides the
  app's own windows while recording.
- Copy-protected apps (Apple Music and most streaming apps) send silence to every recorder,
  including over USB from an iPhone.
