# Changelog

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
