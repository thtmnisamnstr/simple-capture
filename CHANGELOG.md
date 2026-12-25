# Changelog

## 0.2.0 (unreleased)

simple-capture now works with the simple-capture app for iPhone and iPad, and with your other
Macs. It still has no account and never connects to the internet: devices talk to each other
directly on your local network, encrypted, and only after you pair them.

### Your devices (Mac)
- Pair an iPhone, iPad or another Mac with a short code, then copy projects and exported videos either
  way from Library › Your Devices. Copies resume after a dropped connection.
- Edit a Mac project on your iPhone or iPad and send it back: it takes the original's place, which goes
  to the Trash. If both changed, both are kept.
- Paired devices can copy while simple-capture is open, unless you turn off "Let Other Devices Copy with
  This Mac". macOS asks once for Local Network access.
- Handoff continues a project open in the editor on your other device, and Share… sends one with AirDrop,
  Messages or Mail.

### Record (Mac)
- Your iPhone as a remote: start, pause, stop, switch the source and add markers.
- Your iPhone or iPad as the camera or microphone, kept in sync, with a live picture in the preview.
- Speaker notes: a window to read from that scrolls by itself and is not in the recording.
- Show keyboard shortcuts, off by default: the shortcuts you press appear in the video as text you can
  change. What you type is never noted. macOS asks for Input Monitoring when you turn it on.
- Change the microphone or camera while you record, from the Switch button. If one is
  unplugged, choose another and the recording goes on.

### Edit
- Captions on macOS 26 or later: speech recognized on your Mac becomes text that follows your cuts, by
  itself for new recordings if you like. In 9:16 it stays clear of the buttons TikTok, Reels and Shorts
  draw over the video.
- Voice-over: play the video and talk over it. It has its own lane and volume.
- Even loudness and less noise: two switches in the Audio tab.
- Hold a frame (H) while you explain it.
- Zoom in on part of the screen (Z), or let Zoom to Clicks do it for you.
- Arrows, boxes and highlights (D) that stay on what they mark through cuts and zooms.
- More camera takes, each cut and placed like the first, and kept if the app quits while you record.
- Space, round corners and a shadow around the screen.
- In a tall frame, put the screen above the camera, which fills the space below (Frame tab).
- Turn on "Change the pointer later" before recording, and the Frame tab can make the pointer larger,
  smooth how it moves, hide it while it rests, or show clicks another way. Version 0.1
  shows no pointer in these recordings.
- Add Shortcut, in the Text tab, shows a keyboard shortcut at the playhead.
- Markers show as flags on the ruler; `;` and `'` jump between them. Press M to add one, name them under
  Markers…, and copy the named ones as chapters for a video description.
- Export only the part you marked with I and O, or save the frame you are on as a picture (F).
- Blur boxes have their own tab, with Blur or Black. Find Text to Hide looks for email addresses, card
  numbers, access keys and passwords on the screen, and suggests boxes for you to check.
- When a project is on two devices, simple-capture says which copy was changed later, in Your
  Devices and when you continue it from another device, and can bring the other copy here next to yours.
- Duplicate a project in the Library, and go back to an earlier version of it in the editor.
- The same tabs and names as the iPhone and iPad app.

### Library
- Import Video… turns a video you already have into a project. You can also drag videos and `.sc`
  projects onto the Library.
- Damaged or newer projects stay in the Library, and "Add from folder…" adds projects from anywhere.
- Double-click a recording in Finder to open it in the editor.
- The editor says when a project has something from a later version that this one can't show.

### Changed
- Stop is offered only once a recording has started.
- Quick export and the "TikTok, Reels & Shorts" export keep the recording's frame rate.
- System audio goes on when you change the output device while recording.
- An audio interface with many inputs is heard whichever input your microphone is on.
- Canceling an export stops it at once.
- The editor's preview comes back by itself when the system has taken its video decoder away.
- Sheets and panels work from the keyboard: they take it when they open, close with Escape and give it back.

### Linux
- Speaker notes show in a recording of the screen they are on, because Linux can't leave a window out.
  Show keyboard shortcuts and Find Text to Hide are not available.
- With "Change the pointer later" on, zooms can go to where the pointer stops.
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
