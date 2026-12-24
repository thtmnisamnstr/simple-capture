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

- **Edit by transcript.** Read a recording as text, delete words or sentences, and the video is cut
  to match. If speech recognition proves reliable enough at it, also find every "um" and "uh".
  Needs macOS 26 or iOS 26, like captions.
- **Captions as a file.** Save SRT or VTT next to the video.
- **Clearer voice.** One switch that reduces room noise and evens out loudness. The original sound
  is kept.

### After that

- **Find sensitive text.** Suggest boxes over things that look like email addresses, card numbers or
  access keys, for you to review. The search runs on your device.
- **Voice-over.** Record narration in the editor without a camera.
- **Know which copy is newer.** When the same project is on two devices, say which copy is older,
  and offer both if each was edited.

### Later

- Join several recordings in one project.
- Save the current frame as an image.
- The interface in more languages.

## Desktop

### Next

- **Chapters from markers.** Copy a chapter list for a video description.
- **Windows out of experimental.** Test on real Windows computers and sign the installer.
- **Open from Finder.** Double-click a recording that is already in the Library to open it.
- **Pointer position on Linux**, so zooms can follow the pointer there too.

### After that

- **Show keyboard shortcuts** on screen in a recording. Off by default, and shortcuts only, never
  what you type.
- **Speaker notes** beside the camera that stay out of the recording.
- **iPhone as the Mac's camera**: offer a mounted iPhone when it is there.
- **Change the microphone or camera** while recording.

### Later

- Captions made on Windows and Linux.
- HDR recording.
- Keep the last few seconds after something happens.

### Windows and Linux are experimental

The Windows and Linux builds pass their automated tests but have had little use on real computers.
Before Linux stops being experimental:

- a full pass of [MANUAL_TEST.md](MANUAL_TEST.md) on real GNOME and KDE Plasma desktops, including
  the Snap and the Flatpak;
- then the app goes to Flathub, with a manifest written by hand
  ([why](../packaging/flatpak/README.md#submitting-to-flathub)).

## iPhone and iPad

### Next

- **Ready for Apple's April 2027 requirements**: built with the iOS 27 SDK, with iPhone Duo
  screenshots in the App Store.
- **Screen recording on iOS 27.** Apple has replaced the method the app uses to record the screen.
  Try the new one, and keep the current one for iOS 26.
- **Better sound from AirPods** and other Bluetooth microphones that support it.

### After that

- **Move screen recording to the new method** on iOS 27, if the trial works out.

### Later

- Front-camera framing.

## Not planned

- Share links, comments, or anything that needs an account or a server
- AI voices, avatars or script writing
- Meeting notes
- Live streaming
- A library of transitions and effects
- Update checks inside the app (the stores and package managers do that)
- Intel Macs
