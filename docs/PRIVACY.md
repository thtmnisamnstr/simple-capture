# simple-capture Privacy Policy

Effective date: December 23, 2026

simple-capture is a screen recorder and editor. This policy covers every copy of the app: the
one on the Mac App Store, the builds published on GitHub (and installed through Homebrew), and
simple-capture for iPhone and iPad, which shares the App Store listing with the Mac app and is
covered in "iPhone and iPad" below.

## In short

simple-capture collects no data. It has no account, no ads, no analytics, no crash reporting and
no tracking, and it never connects to the internet, so nothing you record or do in the app is
sent to the developer or to anyone else. Your recordings stay on your devices. They move between
your own iPhone, iPad and Mac only when you copy, send or share them. The app's own copies go directly
over your local network, encrypted, without passing through any server, unless you turn on copying
through your own iCloud Drive.

## What the app collects

Nothing. The developer receives no recordings, files, device details, usage statistics or
personal information from the app, and does not sell or share any data.

## What stays on your computer

simple-capture saves these files on your computer, and only there:

- **Recordings.** Each recording is a folder in `Movies/simple-capture` (`Videos/simple-capture`
  on Windows and Linux) with the recorded tracks, a project file and earlier versions of it,
  thumbnails and a log of that recording. While you record a screen, simple-capture also notes where the pointer is, when its
  buttons are pressed (never what you type) and where the window you record is, in the same folder,
  so the editor can zoom to your clicks. If you turn on "Change the pointer later", it keeps
  pictures of the pointer there too. If you turn on "Show keyboard shortcuts", it notes there which shortcuts you press while
  recording, such as ⌘C, and when. It skips every key that types a character. When an iPhone or iPad records the camera or microphone for a Mac recording, its
  files are copied into that recording's folder after you stop.
- **Exports.** Saved next to the recordings, or in a folder you choose. Videos you copy to the
  Mac from your other devices are saved next to the recordings too.
- **Settings and logs.** Your settings, your speaker notes, export presets, a record of which encoders work on your
  computer, and the app's logs. They are in this folder:
  - macOS (Mac App Store and GitHub alike):
    `~/Library/Containers/com.simplecapture.desktop/Data/Library/Application Support/com.simplecapture.desktop`
  - Windows: `%APPDATA%\com.simplecapture.desktop`
  - Linux: `$XDG_DATA_HOME/com.simplecapture.desktop`, or
    `~/.local/share/com.simplecapture.desktop` when `XDG_DATA_HOME` is not set
- **Your Devices (macOS).** In the same folder: a random identifier for this Mac, the list of
  devices you paired (their names, models and the random identifiers simple-capture made for
  them), the keys that encrypt the link with them, small poster pictures of their projects, and
  files waiting to be sent. The keys are files that only the app can read. The identifier, the
  list and the keys are left out of Time Machine and other backups, so a Mac restored from a
  backup pairs with your devices again.
- **Diagnostics reports.** Created only when you run Diagnostics. A report lists the app's
  version, your displays, cameras and microphones, the encoders that work and the test results,
  with your home folder's name removed. It holds no recordings. It stays on your computer unless
  you choose to send it to someone.

Logs can contain the names of your devices, displays, windows and apps, and file paths. They
never contain link keys or pairing codes, and they are never sent anywhere by the app.

## Permissions and why they are used

macOS asks for Screen Recording, Camera and Microphone only when you press Continue in
simple-capture's Permissions window. Every permission is only for what you use:

- **Screen Recording**: to list your windows and apps, and to record the screen and system
  audio while you are recording.
- **Camera**: only when you choose a camera to appear in the video.
- **Microphone**: only when you choose a microphone to narrate.
- **Input Monitoring**: only when you turn on "Show keyboard shortcuts", so the app can see the
  shortcuts you press in other apps while you record. (Windows needs no permission for this.)
- **Local Network**: for Your Devices (below). macOS asks once, when simple-capture starts with
  sharing on (it is on unless you turn it off) or when you first open Your Devices. If you don't
  allow it, the rest of the app works as before.
- **Files and folders**: the Movies folder for recordings, and any other folder or file only
  after you choose it in a macOS dialog.

What the screen, camera and microphone capture is written only to files on your computer and
processed only there: drawing waveforms, finding silences, finding text to hide, making captions and encoding exports
all happen on your computer. The app never uploads it. You can turn any permission off at any
time in System Settings → Privacy & Security.

## Network

simple-capture never connects to the internet: no servers, no update checks, no analytics, no
crash reporting and no remote settings. The FFmpeg helpers bundled with it are built with network
support turned off. The app does not check for updates itself; the Mac App Store or Homebrew
handles updates when you install it that way. On Windows and Linux the app never opens a
network connection.

On macOS the only connections the app makes are to your own devices on your local network,
through Your Devices. The app carries Apple's outgoing-network entitlement for them and because
the system web view that draws its windows needs it inside the App Sandbox (it loads them from
files inside the app), and the incoming-network entitlement so your paired devices can reach
the Mac.

## Your Devices and the local network (macOS, iPhone and iPad)

- **Pairing.** You pair two devices once by typing a short code that one of them shows (or by
  sending that code to your other device with AirDrop). The code works for two minutes and only
  once, and is never stored. During pairing the two devices set up the keys that encrypt their
  link, inside an encrypted pairing connection, so only they know them.
- **Finding each other.** While sharing is on, the app announces itself on your local network
  with Bonjour (`_simplecapture._tcp`), under the device's name, with a random identifier made by
  simple-capture. Other devices on the same network can see that announcement, as they can for
  AirPlay or printers, but only a paired device can connect. On a Mac, sharing ("Let Other Devices
  Copy with This Mac") is on while simple-capture is open unless you turn it off in Library › Your
  Devices.
- **What is sent, and to whom.** Only to a device you paired, and only what you choose or what
  that device asks for while you use it: the list of your projects and exported videos (titles,
  lengths, sizes, dates and small poster pictures), the projects and videos you copy or send, in
  either direction, the device's name, model and simple-capture identifier, and, for the remote,
  the Mac recorder's status, the names of its displays, and the commands you give (start, pause,
  stop, switch the source, show or hide the camera, add a marker). A Mac lets paired devices
  control its recorder unless you turn off "Let paired devices control recording".
- **The phone as a camera or microphone for a Mac.** The iPhone or iPad records with its own
  camera or microphone, and the Mac collects that recording over the link after you stop, with
  the timing needed to line it up. While it records as the camera, the phone sends that Mac small,
  low-rate pictures from the camera (a few a second, at most 320 pixels on the long side) so you
  can frame yourself in the Mac's preview. They go only to that Mac, over the local network, and
  are never stored by either device.
- **Encryption.** Every connection is encrypted with TLS using a key that only the two devices
  know, goes directly from one of your devices to the other, and passes through no server; the
  developer never receives it. Forget a device in Your Devices to delete its key.

## Handoff, AirDrop and the share sheet (macOS, iPhone and iPad)

- **Handoff.** While a project is open in the editor, the app tells the system so you can
  continue on your other device. Apple's Continuity carries the project's identifier, folder name
  and title, and the device's name and simple-capture identifier, between devices signed in to
  your Apple Account, under Apple's privacy policy. If your other device does not have the
  project yet, it copies it from this one through Your Devices, as above. You can turn Handoff
  off in System Settings → General → AirDrop & Handoff (on iPhone and iPad: Settings › General ›
  AirPlay & Continuity).
- **AirDrop and the share sheet.** Share… sends a project or a video with Apple's AirDrop, or
  with the app you choose (Messages, Mail and others), under their own privacy policies.

## iCloud (macOS, iPhone and iPad)

Some versions of simple-capture can copy recordings between your devices through your own iCloud
Drive. It is off until you turn it on, and versions without it do not show it. When it is on:

- Only the recordings you choose are copied, each with its title, length and date, the name of the
  device it came from and a random identifier that simple-capture made for that device.
- Apple stores the copies in your iCloud account, under Apple's privacy policy, and they count
  toward your storage. The developer has no access to them. macOS or iOS sends and fetches them; the
  app itself still connects only to your own devices.
- A copy is deleted from iCloud when one of your devices adds it to its Library, when you remove it,
  or after 30 days, the next time the device that made it opens simple-capture with iCloud on.
  Turning iCloud off deletes nothing, so remove the copies first if you no longer want them there.

## Text to speech

The voice that reads your text is part of the app and runs on your computer, iPhone or iPad. The
text and the sound are never sent anywhere. Both are kept in the recording's project, so that you
can change the text later; they are deleted with the recording.

## Captions (macOS 26 or later)

Captions are made on your Mac by macOS's own speech recognition: the app hands it the sound of
one track of your recording, and the words come back to the project folder. Your audio is never
sent anywhere. Recognition needs a speech model for the language you choose; when it is not on
your Mac yet, macOS may download a speech model from Apple, and only after you press "Download
from Apple" in the Captions panel or choose a language marked "download from Apple". That download is made by macOS, under Apple's privacy policy,
and carries no recording. A transcript of the speech is kept in the recording's `thumbs` folder
so captions can be placed again after you edit; it is deleted with the recording. If you choose a
language under "Caption new recordings", which is off at first, each new recording is captioned this
way when it is saved.

## iPhone and iPad

simple-capture for iPhone and iPad follows everything above that is not marked macOS, Windows or
Linux. This section says what is particular to it; the iPhone and iPad repository's
`docs/PRIVACY.md` says the same in full, and the app shows a summary under Settings › About ›
Privacy Policy. The App Store privacy label for both apps is "Data Not Collected", and the
phone app's privacy manifests declare no tracking and no collected data.

### What stays on the device

- **Projects.** Each recording or imported clip is a project folder in the app's Documents
  folder, with its tracks, a project file and thumbnails. The Files app shows this folder under
  On My iPhone (or On My iPad) › simple-capture.
- **Recently Deleted.** A project you delete is moved to a hidden Recently Deleted folder inside
  the app's Documents folder and removed for good 30 days later, or sooner when you delete it
  there.
- **Screen recordings in progress.** While a screen recording runs, the app's broadcast extension
  writes it to a folder that only simple-capture and its extensions can read (an App Group
  container on the device). The app moves it into a project when the recording ends.
- **Exports.** Saved where you choose: your photo library, a place you pick in Files, or the
  app's Exports folder (for your other devices).
- **Your Devices.** A random identifier for this device, the list of devices you paired (their
  names, models, the random identifiers simple-capture made for them, and when you paired them),
  and the keys that encrypt the link with them. The keys are kept in the iOS Keychain on this device only; they are not
  synced to iCloud Keychain and are not in backups that can be restored to another device.
- **Recordings for a Mac.** When you use Record for This Mac, the phone's camera and microphone
  files for that recording are kept in the app's folders until the Mac has collected them, and
  deleted 7 days after that.
- **New recordings waiting for a device.** When you choose a device under Your Devices › New
  Recordings (off by default), a copy of each new recording waits in the app's own folder until it
  was sent to that device, you delete the recording, or you turn this off.
- **Remote notes.** Notes you type on the Remote screen are kept on the device, per Mac, and are
  never sent to the Mac.
- **Settings.** Recording defaults, export settings and presets, and editor preferences.
- **Spotlight.** The title, date, length and poster picture of each project are added to the
  search index on the device so you can find a project from Spotlight. iOS keeps this index on
  the device, and a deleted project drops out of it.

### Backups

iOS includes the app's documents, and so your recordings, in your device backups: iCloud Backup
when it is on, and backups you make with a computer. Apple handles iCloud Backup under its own
privacy policy. You can leave the app out of iCloud Backup in the Settings app under your name ›
iCloud › Storage › Backups. Unfinished copies arriving from another device are left out of
backups.

### Permissions

iOS asks before the app can use each of these, and only when you use the feature that needs it.
You can turn any of them off at any time in the Settings app.

- **Screen recording**: iOS's own Screen Broadcast sheet asks you to start every screen
  recording; simple-capture can never start one by itself, and iOS shows that the screen is being
  recorded. The broadcast extension writes the screen, your microphone and the sound of your apps
  only to files on the device; it streams nothing anywhere.
- **Camera**: to record with a camera, add yourself to a project, record a camera take in the
  editor, or record for your Mac as its camera.
- **Microphone**: to record your voice with a recording, and to record for your Mac as its
  microphone. When the microphone is switched off there, the camera records without sound.
- **Photos (add only)**: to save an export to your photo library. The app cannot see your
  photos. Importing a clip uses the system photo picker, which gives the app only the clip you
  pick and needs no permission.
- **Local network**: only for Your Devices, above: to find your paired iPhones, iPads and Macs,
  copy projects and videos with them, use the phone as a remote for your Mac's recorder, and
  record for your Mac. The phone connects only while simple-capture is open and you have turned
  on sharing or started a copy, the Remote or Record for This Mac; while it records for a Mac,
  the connection to that Mac stays open until the recording ends, even if the phone locks. A copy
  you start on the phone can also go on after it locks; iOS shows its progress and a Stop button.
  Copies the app starts by itself (New Recordings) run only while it is open.
- **Notifications**: so the app can tell you "Screen recording saved" when you stop a recording
  from another app. These notifications are made on the device; nothing is sent from a server.

The app uses the cameras to show you the picture before you record, and records only after you start.
What it records is written to files on the device and processed only there (the small preview
pictures it sends the Mac it records for are the one thing sent while recording): drawing waveforms, finding silences, finding text to hide, making captions and encoding exports
all happen on the device.

### Captions, Control Center and Live Activities

- **Captions** are made on the device by iOS's own speech recognition, as on the Mac: your audio
  is never sent anywhere, and iOS downloads a speech model from Apple only after you tap
  "Download from Apple" or choose a language for "Caption new recordings" that is not on the device
  yet. That setting is off at first; with it on, each new recording is captioned when it is saved.
- **The Record Screen control** in Control Center, on the Lock Screen and on the Action button
  only opens simple-capture.
- **Live Activities and the Dynamic Island** show a screen recording's time or a copy's progress;
  the app updates them on the device, never through push notifications from a server.

## Apple

When you get simple-capture from the App Store, Apple handles the download under Apple's own
privacy policy. The developer sees only the anonymous, aggregate reports that Apple gives every
developer. If you have chosen to share analytics with app developers (on a Mac in System
Settings → Privacy & Security → Analytics & Improvements, on iPhone and iPad in Settings ›
Privacy & Security › Analytics & Improvements), Apple may also share anonymous crash reports and
usage data for simple-capture with the developer. You control that setting.

## Sharing your recordings

Recordings leave your devices only when you send them yourself: by attaching an export to an
email or a chat, sharing it, saving it to Photos or Files, or copying it to one of your own
devices. A service you send it with handles it under its own privacy policy.

## Children

simple-capture collects no data from anyone, including children.

## Deleting your data

On a computer, move recordings to the Trash from the Library, or delete the
`Movies/simple-capture` folder (`Videos/simple-capture` on Windows and Linux). To remove
everything, also delete the settings and logs folder listed above for your system, and the app
itself. Forget a device in Your Devices to delete its key.

On iPhone and iPad, delete a project from the Library; it stays in Recently Deleted for 30 days
unless you delete it there too. Forget a device in Your Devices to delete its key, and delete the
app to remove everything it saved. iOS may keep the app's Keychain keys after the app is
deleted; they are of no use without the app, and Forget All Devices deletes them.

Exports you saved elsewhere, and copies you made on your other devices, stay there until you
delete them.

## Changes

Any change to this policy is published in this file with a new effective date. Earlier versions
are in the repository's history.

## Contact

Questions about privacy: open an issue at
<https://github.com/thtmnisamnstr/simple-capture/issues>. Issues are public, so don't attach
recordings or personal information.
