# Roadmap

What we plan to build next in simple-capture for macOS, Windows and Linux, and in
[simple-capture for iPhone and iPad](https://github.com/thtmnisamnstr/simple-capture-ios). These
are plans, not promises: the order can change, there are no dates, and an item may be dropped if it
doesn't work well enough. What is already built is in the [changelog](../CHANGELOG.md).

To ask for something, or to say which of these matters to you, open an issue for the
[desktop app](https://github.com/thtmnisamnstr/simple-capture/issues) or the
[iPhone and iPad app](https://github.com/thtmnisamnstr/simple-capture-ios/issues).

Some things don't change: no account, no analytics, recordings stay on your own devices, and every
version of one app keeps working with every version of the other.

## Both apps

These ship on the desktop and on iPhone and iPad together, so a project looks and sounds the same
on each.

### Next

Words:

- **Edit by transcript.** Read a recording as text, delete words or sentences, and the video is cut
  to match. Cut words stay visible, crossed out, and come back with one click. If speech recognition
  proves reliable enough at it, also find every "um" and "uh". Needs macOS 26 or iOS 26, like
  captions.
- **Captions as a file.** Save SRT or VTT next to the video, and open one made elsewhere, which also
  gives Windows and Linux a way to add captions.
- **Captions that stay readable once posted.** In a vertical video, place them above the buttons
  TikTok, Reels and Shorts draw over the picture, with a guide in the preview that shows that area.

Sound and narration:

- **Sound you can rely on.** Say so when the microphone delivers nothing, pick it up again when it
  comes back, and say why a recording ended if you did not stop it.
- **Voice-over.** Record narration in the editor without a camera.
- **Hold a frame.** Keep the picture still while you explain it.
- **Even loudness, then less noise.** One switch for each. The original sound is kept.

Export:

- **Know the limits before you export.** Say when a video is too long or too large for the place it
  is made for, and keep 60 fps recordings at 60 for vertical video.

### After that

Make a video from more than one thing:

- **Pictures and logos** on the video, placed, sized and timed like text.
- **Your own music or sound file**, with fades, which gets quieter while someone speaks.
- **Join recordings**, or add an intro or a clip from your phone.
- **Crop** a browser bar or a status bar out of a recording.
- **Fade in and out, and one dissolve** between clips.

Fit the place it is for:

- **Vertical layout** with the screen above and the camera below.
- **Markers you can add and name**, and a chapter list from them for a video description.
- **Export a part** of a project, and **save a frame** as a picture for a cover.

Stay safe:

- **Find sensitive text.** Suggest boxes over things that look like email addresses, card numbers or
  access keys, for you to review. The search runs on your device.
- **Know which copy is newer.** When the same project is on two devices, say which copy is older,
  and offer both if each was edited.
- **Duplicate a project, and go back to an earlier version** of it.

### Later

- Save a look (background, spacing, camera and caption style) and use it again, or give it to
  someone as a file.
- A few caption styles, with the spoken word highlighted.
- The interface in more languages.
- Remove the background behind the camera, if it can be done well on the device.

## Desktop

### Next

- **Show keyboard shortcuts** in a recording. First as keys you type in yourself, on every system.
  Then recorded for you: off by default, and shortcuts only, never what you type.
- **Speaker notes** beside the camera that stay out of the recording.
- **Windows out of experimental.** Test on real Windows computers and sign the installer.
- **Open from Finder.** Double-click a recording that is already in the Library to open it.

### After that

- **Change the pointer after recording**: larger, smoother, hidden while it rests, or with a
  different click effect. On Linux this also brings zooms that follow the pointer.
- **Change the microphone or camera** while recording.
- **Export the screen, camera and each sound as separate files** that follow your cuts, to finish in
  another editor.
- **A command line** for recording and exporting from scripts. It exists in the source today, but
  isn't in the installers.
- **iPhone as the Mac's camera**: offer a mounted iPhone when it is there.

### Later

- Captions made on Windows and Linux.
- Leave desktop icons out of a recording.
- Choose your own editor shortcuts.
- Keep the last few seconds after something happens.
- HDR recording.

### Windows and Linux are experimental

The Windows and Linux builds pass their automated tests but have had little use on real computers.
Before Linux stops being experimental:

- a full pass of [MANUAL_TEST.md](MANUAL_TEST.md) on real GNOME and KDE Plasma desktops, including
  the Snap and the Flatpak, and a first try on Hyprland and niri;
- then the app goes to Flathub, with a manifest written by hand
  ([why](../packaging/flatpak/README.md#submitting-to-flathub)).

## iPhone and iPad

### Next

- **Teleprompter.** Your script beside the front camera, at your speed and size, never in the
  recording.
- **Choose the microphone**, AirPods and USB ones included, and see which one is in use.
- **Precise editing by touch.** Step one frame at a time, and select several clips, without a
  keyboard.
- **Share right after saving to Photos.**
- **Ready for Apple's April 2027 requirements**: built with the iOS 27 SDK, with iPhone Duo
  screenshots in the App Store.
- **Try Apple's new way to record the screen** on iOS 27, which replaces the one the app uses. The
  current one stays for iOS 26.

### After that

- **Camera basics**: tap to focus and set exposure, hold to lock, zoom, and stabilization.
- **Move screen recording to the new method** on iOS 27, if the trial works out.

### Later

- Exports that carry on while you use another app, first on iPad.
- A preview on an external display, and Apple Pencil in the editor, on iPad.

## Not planned

- Share links, comments, posting to other apps for you, or anything else that needs an account or a
  server
- AI voices, avatars or script writing
- Meeting notes
- Live streaming
- A library of transitions, effects, templates, music or stock footage
- Professional editing tools: color grading, multicam, motion tracking, plug-ins
- Update checks inside the app (the stores and package managers do that)
- Intel Macs
