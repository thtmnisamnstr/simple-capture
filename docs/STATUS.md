# Status

**RELEASE HOLD: 0.2.0 waits for the owner's release pass.** Everything for 0.2.0 is on
`release/0.2` (pull request #66) at version 0.2.0. Do not merge it or tag a release until the owner
passes ★ Gate D6 (docs/IOS_PLAN.md D6) with the steps in docs/MANUAL_TEST.md §14, which also cover
the Capture gate and D7.

**M3–M7 built on branch `m3` (2026-11-21) under the owner's "Build the rest of it out"; no ★
stops were taken, so every milestone from M2 on waits for the owner's hands-on review.** M1 is
merged to `main` (35b7d3e); M2 is on `m2` and also contained in `m3`.


> The M0 spikes (`spikes/`, prototypes and their reports) were removed before 0.1.0; paths to them
> in these docs refer to commit d05da49 and earlier.

> **One Mac app (2026-11-25, ADR-058):** the DMG, Homebrew and Mac App Store builds are the same
> sandboxed app with the LGPL FFmpeg and no gifski, so on macOS H.264 and HEVC exports use
> VideoToolbox and GIFs use palette mode. Mac numbers below for x264, x265 and gifski were
> measured with the earlier GPL helpers; they now describe Windows and Linux.

## Release review of 0.2.0 (2026-12-23)

Two read-only reviews of `v0.1.1..release/0.2` found nothing that blocks the release. Projects go
0.2.0 → 0.1.1 (edit and save) → 0.2.0 without losing markers, takes, captions or phone captures.

Fixed on `release/0.2`: a sound track that never got a sample no longer makes the editor refuse the
recording; reopening the open project saves it first; "Add a marker" leaves its default keys alone
when another action has them; Import Video… no longer offers GIFs; a start that fails lets armed
phones go; the inspector's tabs and the timeline bar fit; opening Your Devices no longer restarts
the server under a running copy; stopping it no longer waits for a stalled device; a helper that
dies is started again (five times at most); a pushed project can't name a capture folder outside
itself or crash the helper with impossible times or sizes; a replaced link key reaches the running
server; a recording in progress is listed without hashing it.

The live e2e run found one more: quick export wrote 30 fps from a 60 fps recording (since the M5
export, so in 0.1.1 too); it follows the recording again. Its step 3 predated ADR-039 and expected
an app recording to be the whole display; it now checks the crop, and that a second window opened
inside it is picked up.

The four small things left open then are fixed since: see the second review, 2026-12-25, below.

## After the release review: more for 0.2.0

The owner asked on 2026-12-23 for more features in the same pull request, without a release yet.

- [x] Send back from the phone, desktop half (ADR-096): `land_back` in `sc_core`, feature `send_back` in
  the link, the Trash and "in use" rules in the app, and what Your Devices says. The iPhone half is in
  the iOS repo. By hand: MANUAL_TEST SB1 to SB5.
- [x] Smoother phone copying: copies started on the phone go on after it locks, and new recordings can go
  to one chosen device by themselves (iOS repo ADR-090, ADR-091). Phone-side only; the Mac needs no change.
  By hand, in the iOS repo's MANUAL_TEST: SC1 to SC9.
- [x] Camera takes are never thrown away by an error, a closed window or a crash (ADR-097), and an autosave
  can't drop one that arrives during its write. By hand: MANUAL_TEST CT14 to CT16.
- [x] New recordings captioned by themselves in a chosen language (ADR-098, macOS 26). By hand: MANUAL_TEST
  AC1 to AC5.
- [x] Zooms, by hand or from the recording's clicks, and space, round corners and a shadow around the
  screen (ADR-099). By hand: MANUAL_TEST ZF1 to ZF9.
- [x] Arrows, boxes and highlights that stay on what they mark (ADR-100). By hand: MANUAL_TEST DR1 to DR7.
- [x] iCloud transfer, both ways, Mac half (ADR-101; D9.1 as changed by the owner on 2026-12-23), built
  and tested against a stand-in folder. By hand with the folder: MANUAL_TEST IC1 to IC6.
- [ ] Turning iCloud on for the App Store and direct-download builds, after 0.1.1 has shipped:
  RELEASING.md, "Turning on iCloud", then MANUAL_TEST IC7 to IC9 on real devices.
- [x] Dependabot's open updates folded in, so 0.2.0 is one pull request (owner, 2026-12-24): wgpu 31.0.1
  (#59) and the windows crate 0.101.0 (#62), both with code changes; Rust 1.100.1 (#5) was already here.
  wgpu 31 tries out indirect command buffers on every new Metal device, which the iOS simulator aborts on,
  so on iOS `sc_render` makes a strict adapter, which leaves that out. In the simulator the GPU tests match
  the CPU ones; the owner's device pass covers wgpu 31 on a real iPhone or iPad.
- [x] [ROADMAP.md](ROADMAP.md) for both apps. Flathub is on hold until Linux is no longer experimental, and
  needs a manifest the owner writes by hand (`packaging/flatpak/README.md`).
- [x] A project from a later version says what this one leaves out (ADR-103); captions in a 9:16 frame stay
  clear of the social apps' buttons (ADR-104); the vertical export keeps 60 fps. Tests in `uses.rs`,
  `captions/editor/tests.rs` and `crates/text/tests/captions.rs`. By hand: MANUAL_TEST X16, CV1 to CV3.
- [x] Stopping a copy ends it within a second when the other device has stopped reading. `LinkClient.close`
  waited for its goodbye to be sent, for more than 30 seconds in the test; the serving side already had the
  limit, and both now use it. `ClientRawTests.testCloseEndsAPushToADeviceThatStoppedReading` fails without
  the fix.

## 0.2.0: "Explain it" and "Polish and safety"

The owner asked on 2026-12-24 for these two groups of the roadmap in the same pull request, in that order.

- [x] Hold a frame (ADR-105). Tests in `edit/tests.rs`, `timeline_audio.rs`, `export_hold.rs` and
  `ui/tests/editor.test.ts`. By hand: MANUAL_TEST HF1 to HF6.
- [x] Voice-over (ADR-106). Tests in `sounds/tests.rs`, `timeline_audio.rs`, `voice_over.rs` and
  `ui/tests/takes.test.ts`; the editor's panel and lane checked against the mock in a headless browser.
  Not run with a real microphone yet: MANUAL_TEST VO1 to VO9.
- [x] Even loudness and less noise (ADR-107). Tests in `voice/tests.rs` and `timeline_audio.rs`, and on
  synthesized speech. By ear: MANUAL_TEST EL1 to EL5.
- [x] Speaker notes on the desktop (ADR-108). Tests in `app/src/notes.rs` and `ui/tests/notes.test.ts`;
  the window, bar and panel row looked at in a headless browser. In the app: MANUAL_TEST SN1 to SN4.
- [x] Add Shortcut in the Text tab: a pressed shortcut becomes a text item with the Keys style, so older
  versions show it as it is. Tests in `ui/tests/shortcuts.test.ts`. In the app: MANUAL_TEST KS1, KS2.
- [x] Recorded keyboard shortcuts, off by default (ADR-109). Tests in `keys/tests.rs`,
  `session_synthetic.rs` and both watchers; the Windows one is only compiled here. With the owner's
  Input Monitoring grant (2026-12-25), `just test-live simple-capture-capture-macos sck_ sck_shortcuts` passes:
  one enabled tap that only listens to key presses, gone when the recording stops. Simulated key presses
  (2026-12-26, a temporary program on GitHub's macos-26 and windows-2025 machines: a real `Session` with
  synthetic pictures and the system's own listener): the shortcuts of KR2, KR3 (French) and KR5 became
  text; typing, the app's own shortcut, AltGr+E and a press after the stop did not. macOS 3 of 3 and
  1 of 1 (French), Windows 3 of 3. Still by hand: KR1, KR4, a password field, a real keyboard.
- [x] The screen above the camera (ADR-110). Tests in `takes.rs`, `uses.rs` and `ui/tests/editor.test.ts`;
  the panels looked at in a headless browser. In the app: MANUAL_TEST SA1 to SA5.
- [x] Markers that can be added and named, and a chapter list (ADR-111). Tests in `markers.rs`,
  `edit/tests.rs` and `app/src/editor.rs`; the panel looked at in a headless browser. In the app:
  MANUAL_TEST MC1 to MC4.
- [x] Export a part, and save a frame (ADR-112). Tests: `export_formats.rs` compares the part with the same
  part of the whole, picture and sound, through the real FFmpeg; `export_poster.rs`. The sheet and the bar
  looked at in a headless browser. In the app: MANUAL_TEST EP1 to EP4.
- [x] Finding text to hide (ADR-113). Tests: `sensitive/tests.rs`, `decode/tests/sensitive.rs` with a
  stand-in reader, and `av-apple/tests/text.rs` with Apple's real recognition on a drawn page. The panel
  looked at in a headless browser. The Windows reader is only compiled. In the app: MANUAL_TEST FT1 to FT5.
- [x] Which copy is newer (ADR-114). Tests: `edited/tests.rs`, `the_list_says_which_copy_was_changed_later`,
  `the_time_of_the_last_change_travels_and_a_newer_copy_is_offered`, and old-peer listings both ways in
  `MessageTests`. The iCloud sheet and the editor's line looked at in a headless browser. Not run between
  two real devices: MANUAL_TEST NC1 to NC5.
- [x] Duplicates and earlier versions (ADR-115). Tests: `versions.rs`, `a_duplicate_is_a_project_of_its_own`.
  The Library and the panel looked at in a headless browser. Not run in the app: MANUAL_TEST DV1 to DV5.
- [x] Change the pointer after recording (ADR-116). Tests: `core/pointer/tests.rs`, `player/tests/pointer.rs`, `a_pointer_kept_apart_is_left_out_of_the_picture_and_logged_with_its_looks`, `the_log_follows_a_window_that_moves`. Not run on real Windows or Linux.
- [x] Another microphone or camera while recording (ADR-117). Tests: `another_microphone_and_camera_carry_on_in_the_same_files`, `a_recording_moves_to_another_camera_and_the_preview_follows`, `another_microphones_format_carries_on_in_the_same_file`. Not run with real devices.
### Review of the whole pull request (2026-12-24)

- [x] Seven reviews by area (core, player and export, recording, device link, UI, packaging and docs, the phone
  app). None found anything critical. Fixed here with tests where one can be
  written: rules in ADR-118, the rest are fixes to what the ADRs already say.
- [x] Unused code removed; crates, Vite and the Flatpak's source lists brought up to date.

### Second review: every known issue, unused and duplicated code (2026-12-25)

The owner asked on 2026-12-25 to fix every known issue, to clean up both repositories and to review the
changes again. Six reviews by area looked for bugs, unused and duplicated code and slow paths; rules that
changed are in ADR-119.

- [x] Known issues: a camera take or voice-over is added as a whole or not at all, also on a full disk; a
  Library recording opens from Finder; a large Library is listed at once and hashed in the background; a
  large copy is put in place off the helper's thread; a paired device can't hide which key it used; the
  AppImage has its own menu entry; nothing is built or published before the version check. Each has a test
  that fails without the fix, except the last two, which only CI and a tag can show.
- [x] Recording: silence is written in pieces, system audio follows the output device, any input of an audio
  interface is heard, a camera that fails to open on Windows is let go, and the pointer, resampling and
  Linux microphone watching cost less.
- [x] Editor and Library: the preview comes back after the system took its decoder; undo steps end with the
  drag or the wheel; panels and sheets take the keyboard and give it back; nothing of the last project stays
  when another is opened. 88 checks in a headless browser against the mock, not in the app.
- [x] Licenses: every package carries the notices of its native code and of gifski's crates, and the helper
  source archive holds those crates.
- [x] Unused code removed and duplicates merged in the engine, the app, SimpleCaptureKit, the interface, CI
  and the packaging scripts.
- [x] Two more reviews, by readers who had not seen the fixes, found nine things in them or next to them, all
  fixed: a phone's copy went to the old folder when its recording was renamed while the phone slept, Reload
  could save the project as it was over the merged one, a canceled copy waited for the next launch, a rename
  could meet a merge, a crash in a merge left a second file, the export after recording could miss the
  phone's sound, a pop on another input made the voice quieter for good, one failed question to the Linux
  portal turned the separate pointer off, and a changed gifsicle notice could be missed by CI's cache.
- [x] A preview that stayed empty on the iPhone simulator (iOS SR.26): when the first picture failed, the
  engine kept asking the reader that had failed. `a_first_picture_that_fails_can_be_asked_for_again` fails on
  the engine of that run (4b2627d). Saved frames and posters give the GPU back before they are encoded.
- [x] A stop could overtake the news of a section that was just opening, so the project had no section for a
  file that was on disk (0.1 has this too). Found through a CI failure of
  `duration_is_exact_when_the_stop_comes_late` on Windows. `a_stop_while_the_first_encoder_starts_keeps_the_section`,
  `a_stop_while_a_switched_source_opens_keeps_both_sections` and
  `frames_that_arrive_while_the_first_encoder_starts_are_counted` fail without the fix.
- One limit stays: while a device paired before pair keys (ADR-091) is still paired, a device that once held
  this Mac's link key can connect with it, under any name except that of a device with a pair key. It ends
  when the last such device is forgotten or paired again, which replaces the link key.

## 0.2.0: more to put on a video (2026-12-26)

The owner asked on 2026-12-26 for what TikTok, Reels and Shorts offer, pictures and logos, music, joining
recordings (also track by track), fades, a dissolve and other transitions, and separate files, in the same
pull request and in the phone app. The roadmap no longer lists them.

- [x] Export shortcuts for TikTok, Reels, Shorts and YouTube (ADR-120), in place of an overlay that was a
  misreading of the request. Tests in `places.rs`, `export/tests/export_places.rs` (a real 1080 × 1920 file from
  a 640 × 360 recording; the bitrate ceiling on noise, with x264 and VideoToolbox) and
  `ui/tests/exporting.test.ts`. In the app: MANUAL_TEST SO1 to SO5.
- [x] Pictures (ADR-121). Tests in `pictures/tests.rs`, `player/tests/laid_over.rs` and `golden.rs`. In the
  app: MANUAL_TEST PC1 to PC6.
- [x] Music (ADR-122). Tests in `sounds/tests.rs` and `timeline_audio.rs`. The Linux and Windows helpers read
  MP3 and WAV only since this change, which CI builds. By ear: MANUAL_TEST MU1 to MU4.
- [x] Transitions and fades (ADR-123). Tests in `edit/tests.rs`, `render/tests/mix.rs` (the GPU against the
  CPU for every kind) and `laid_over.rs`. In the app: MANUAL_TEST TR1 to TR4.
- [x] Joining recordings (ADR-124). Tests in `join/tests.rs`, `edit/tests.rs` and `av-apple/tests/phone_fixture.rs`.
  In the app: MANUAL_TEST JR1 to JR6.
- [x] Separate files (ADR-125). Tests in `export/tests/export_separate.rs` through the real FFmpeg. In another
  editor: MANUAL_TEST SF1 to SF3.
- [x] Crop, turn, filters and colour (ADR-126), backwards and speed curves (ADR-127), green screen (ADR-128),
  videos over the video (ADR-129), movement (ADR-130), voice and sound effects (ADR-131), caption looks
  (ADR-132), a cover (ADR-133), stickers and emoji (ADR-134): the owner's list of 2026-12-26, items 3 and 4,
  approved "in their entirety". Tests: `render/tests/finish.rs` (GPU against CPU), `player/tests/dressed.rs`,
  `timeline_audio.rs`, `export_film.rs`, `export_poster.rs`, `export_sound.rs`, `av-apple/tests/people.rs`,
  `text/tests/captions.rs`, `core/tests/effects_math.rs` with `ui/tests/effects.test.ts` and
  `overlays.test.ts`. The interface was looked at in screenshots of the browser mock only. By eye and ear:
  MANUAL_TEST §10ak to §10as; green screen with a real person was not tried by anyone yet.
- [ ] Text to speech (ADR-135): the owner approved the voice and ONNX Runtime on 2026-12-27. Built: the library
  (`third_party/voice`), words to sounds and the voice (`crates/voice`), speech in a project and captions from
  its text (`crates/core`), the editor. Tests: `voice/tests/speech.rs` with the real voice,
  `export/tests/export_speech.rs` (each exported word is the voice's, when the project says),
  `core/src/speech/tests.rs`, `ui/tests/speech.test.ts`. **Open, for the owner:** `app/tauri.bundle.conf.json`
  needs `"../third_party/out/voice/": "voice/"` under `resources`; until then a packaged app says that text to
  speech isn't part of it. (The Flatpak installs the voices itself.) The iPhone and iPad app has it too
  (its ADR-116).
- [ ] **Open, for the owner:** the licence and advisory check (`just deny`) is red for RUSTSEC-2026-0724 in zbus 5.
  zbus 6.9 has the fix, but with it the Flatpak cannot record on Ubuntu 24.04 and Debian 12 (tried on
  2026-12-27, seen in CI, taken back). ADR-102 says who could use the hole: only a program that could end the
  app anyway. Suggested: `ignore = ["RUSTSEC-2026-0724"]` in `deny.toml` with that reason, until Ubuntu 24.04
  is no longer supported.
- [x] Everything up to ADR-125 was reviewed twice, by readers who had not written it. They found 25 things, all
  fixed: among them a joined recording whose sound was shorter than its picture stopped the sound, a camera
  take slid past the end of its screen moved what came after it, and clicks of one part counted for the other.
- [x] ADR-126 to ADR-134 were read through once more on 2026-12-27 by their author, not by a separate reviewer.
  Fixed, each with a test: a phone's upright video over the video came out sideways on Windows and garbled on
  Linux, and drifted from its sound (`a_video_from_a_phone_is_upright_and_in_time`, and on Windows
  `a_video_from_a_phone_is_turned_upright`, passed in CI); a vignette or a new background jumped when a cropped
  clip was straightened; a paused frame kept the blur of the other kind of green screen; a cover took an export
  past its size limit; the editor asked for thumbnails by an address that two projects shared; a change to a
  moving item with the playhead past its end made a keyframe nobody sees.
- [x] A window that closed (or a camera that was unplugged) while a recording's first section was still
  opening was never told, and the recording went on without a picture (0.1 has this too). Found through a CI
  failure of `source_lost_then_switch` on Windows. `a_source_lost_while_the_first_encoder_starts_is_told` fails
  without the fix.

## iPhone and iPad companion

The plan is [IOS_PLAN.md](IOS_PLAN.md) (frozen). Part E tasks are worked here, one branch and one
pull request each (`companion/<task-id>`). On 2026-12-01 the owner asked for the build to carry on
autonomously without stopping at ★ gates; every gate below therefore stays open until the owner
runs it, and work that depends on a gate is marked provisional.

- [x] D0.1 Baseline and bookkeeping: `just ci-local-fast` on untouched `main` (44a1cca) passed after the xcode-select switch (12 min); CLAUDE.md section and this checklist added
- [x] D1.1 Render crate on iOS: no macOS-only cfg left in crates/render; clippy -D warnings for aarch64-apple-ios and -sim; `cargo test -p simple-capture-render` passes
- [x] D1.2 New crate `crates/av-apple`: five files show as renames; the grep check prints nothing; iOS clippy passes; `just test-live simple-capture-capture-macos av_live` 5 passed
- [x] D1.3 CI keeps the iOS build honest: `scripts/ci/ios-check.sh` passes locally for both targets; macOS `fast` job step added; ADR-060
- [x] D2.1 SPEC wording and ADRs (pull request #17, rebased and brought up to date with ADR-074 to ADR-089 on 2026-12-04; ADR-064 to ADR-067 hold the plan's four titles). Verified: #17 was merged on 2026-12-05 and is on `release/0.2`; the gate row below stays open until the owner says it passed
- [x] D3.1 Helper spike (branch `spike/companion`, never merged): P1 `swift build -c release --arch arm64 --product sc-companion …` builds; P2 fixture to `probe-link --endpoint` prints `ok` (a wrong key fails the TLS-PSK handshake); P4 `scripts/mas-build.sh --adhoc` with the D6.1 edits ends `mas-check: … pass (ad hoc)` and prints the `.pkg`; P6 the helper exits 0.002 to 0.005 s after stdin closes; P5 reached the model check without any prompt but stopped at `model en-US supported` (no download without the owner); P3 is the owner's. Results and decision (go, provisional): ADR-071. Gate D3 stays open
- [x] D4.1 Package and protocol codec: `swift build` and `swift test --package-path apple/SimpleCaptureKit` pass (golden bytes and round trips for all 18 G.5 messages, framing limits, `rev` golden from Python, path rules); `scripts/ci/netcheck.sh` ok and its section 5 fails on a planted `import Network`; ADR-061
- [x] D4.2 Transport: `swift test --package-path apple/SimpleCaptureKit --filter SCLinkTests` passes (22 loopback tests: list/manifest/get, resume, `changed`, SHA mismatch, wrong key, `bye{background}` then resume, pairing (the Mac saves before `pair_done`; no `pair_done` when saving fails), busy, pings one interval after the last activity, raw-frame errors from either side, negotiated TLS 1.2 PSK AES-128-GCM, the built `sc-link-fixture`); `grep -rn NWBrowser apple/SimpleCaptureKit/Tests` prints nothing; SCLink and SCSpeech build for generic iOS with xcodebuild; netcheck ok
- [x] D4.3 Helper and Rust wrapper: `sc-companion link` (G.6) in a new `SCCompanion` target; `swift test --package-path apple/SimpleCaptureKit` 79 passed (16 new: every command through a fake transport, QR rows read back by CoreImage, one real loopback pull); `cargo test --locked -p simple-capture-helpers` passes incl. `tests/companion_link.rs` (built helper + `sc-link-fixture` over `SC_LINK_ENDPOINT`/`SC_LINK_KEY`, byte-identical pull, exit within 1 s of stdin closing; prints "skipped: …" when the Swift build is absent); `jsonl.rs` tests; netcheck ok; ADR-072. Plan path note: Swift 6.4 puts the release build in `.build/out/Products/Release` (symlinked as `.build/release`), not `.build/arm64-apple-macosx/release`; `locate` checks both
- [x] D5.1 Damaged or newer projects stay visible: `cargo test -p simple-capture-core missing_files` and `-p simple-capture-app library:: editor::tests` pass (newer schema, broken JSON and `.sc-incoming` decoy; "This recording is missing files: …"); `pnpm --dir ui test` 63 passed, `pnpm --dir ui check` 0 errors; clippy -D warnings; ADR-068
- [x] D5.2 "Add from folder…": `cargo test -p simple-capture-app import::` 8 passed (same-volume rename keeps the inode, duplicate id at the same and a new rev, missing track, copy skips `.lock`/`thumbs`, sweep, G.5 rev); `pnpm --dir ui test` 64 passed incl. the footer button test; `pnpm --dir ui check` 0 errors; clippy -D warnings; ADR-069
- [x] D5.3 A phone-made fixture: `just fixture` in the iOS repo (c3e42b8) → `crates/tracks/tests/fixtures/phone-v1.sc` (HEVC 320×180, 2 s, 72 KB); `cargo test -p simple-capture-core --test phone_fixture` (ProjectV1::load) passes on all three CI runners; `-p simple-capture-av-apple --test phone_fixture` passes on macOS; `-p simple-capture-tracks --test phone_fixture` failed on the camera track (frame at 1.0 s was 30, not 27), fixed with the fps filter for `.mov` tracks (ADR-070), now passes on macOS (bundled helper and FFmpeg 9.1) and on CI Ubuntu. Windows, 2026-12-24: on a hosted windows-2025 machine with the FFmpeg helper `package.yml` ships and `SC_REQUIRE_HELPERS=1`, `phone_fixture_decodes` and the three `roundtrip` tests pass with nothing skipped (temporary run 51632295105). The everyday `ci.yml` Windows job still has no FFmpeg and skips them
- [x] D6.1 Bundle, sign, check (`companion/d6`): `scripts/stage-helpers.sh` builds `sc-companion` with `swift build -c release` and stages it as `app/binaries/sc-companion-$triple` (left out of the LGPL check by name); `externalBin` and the two Info.plist keys added; `mas-check.sh` applies the LGPL check to the FFmpeg helpers only, requires `sc-companion` with no `NSURLSession`/`CFNetwork` in `nm -u`, four signed executables and both keys. `SC_MAS_HELPERS=…/third_party/out/macos-arm64 scripts/mas-build.sh --adhoc` ended `mas-check: …/simple-capture.app and …/simple-capture_0.1.0_mas.pkg pass (ad hoc)` and printed the `.pkg` path (6 min 36 s); `Contents/MacOS/sc-companion` is signed `com.simplecapture.desktop.sc-companion`, hardened runtime, `app-sandbox` + `inherit`; `scripts/mas-check.sh --entitlements` passes unchanged; the `package` workflow runs on the pull request
- [x] D6.2 App glue (`companion/d6`, ADR-075): `app/src/link.rs`, the plan's eight `link_*` actions plus `link_exports`, `link_pull_export`, `link_push` and `link_save_export` (ADR-074 both ways); the helper is spawned by `link_open` only; `link-changed`, `link-progress` and `library-changed` through `Core::emit`; a finished pull lands through `import::land`. `cargo test --locked -p simple-capture-app link:: import::` passes: argument checks, the stub (`{"available": false}` for every action, compiled and tested on every OS), and the D4.3 loopback run extended in `link.rs` (built helper and `sc-link-fixture`, pull landed into a temporary Library with `imported_from`, "Already on this Mac", export fetched and saved twice, a video and a project pushed byte for byte, no key in any event). Plan note: the land test lives in the app crate, since `crates/helpers` cannot depend on the app binary
- [x] D6.3 Library UI (`companion/d6`, ADR-075): footer "Copy with iPhone or iPad…" (macOS only; the plan's "Copy from…" renamed because the sheet copies both ways) and "Send to iPhone or iPad…" for the selected recording; `ui/src/components/library/LinkSheet.svelte` (QR as an SVG path from the module matrix with a countdown, devices, Projects with posters and "Already on this Mac", Videos, Send a video…, progress, paused, denied, errors, Save… for a fetched video); `pnpm --dir ui test` (mock flow: pair, pull, export pull and save, push of a project and a video, cancel) and `pnpm --dir ui check` pass; no `set_focus` or System Settings calls
- [x] D6.4 The words users read: store half done (`companion/store-fields`: `appstore/review.json`, `appstore/check.py`, `scripts/asc/test_asc.py`); the rest (README, PRIVACY, the About text "It has no networking code", LICENSES) was in its own pull request, #51, merged on 2026-12-05
- [x] D6.5 Manual test script (`companion/d6`): `docs/MANUAL_TEST.md` §10i, DL0 to DL12 as the plan lists, DL13 to DL15 (send a project, send a video, fetch a phone video) and PH0 to PH4 (with a manual copy on Windows or Linux)
- [x] D7.1 Captions core: `crates/core/src/captions.rs` (G.7); `cargo test --locked -p simple-capture-core captions` 13 passed (cuts, a split through a word changes nothing, 2x and 0.5x speed, duplicated and reordered clips, hidden and muted clips, unlinked mic, sentence/pause/32-char/4 s breaks, 300 ms minimum, no overlaps over 400 dense words, stable fingerprint, marker round trips); clippy -D warnings; ios-check ok; ADR-062
- [ ] D7.2 Speech in the helper. Library half done: `SCSpeech.Transcriber` (SpeechAnalyzer, word time ranges, AssetInventory status and explicit download, `Recognizer` protocol, `locales()`); `swift test --filter SCSpeechTests` passes with a fake recognizer (8 tests); builds for macOS 14 and generic iOS; ADR-063. Helper half done (`companion/d7-2-helper`): `sc-companion transcribe` and `locales` through `SCCompanion.SpeechCommands`, `unsupported` before macOS 26; `swift test --package-path apple/SimpleCaptureKit` 85 passed (5 `SpeechCommandsTests` with a fake recognizer, 1 new SCSpeech test); `locales.installed` now follows the model status (ADR-073). Still open: the by-hand recognition run on a `say` WAV. On this Mac the en-US model is listed by `installedLocales` but not reserved for the helper (AssetInventory status `supported`), so the run prints `model_not_installed`; it needs the owner to approve the AssetInventory download (owner steps under the gate table). A hosted macOS 26.7 machine can't stand in: `sc-companion locales` returns an empty list there and `transcribe` answers `unsupported_locale` (2026-12-24)
- [x] D7.3 Editor (`companion/d7-3`, ADR-079): `app/src/captions.rs` with `captions_status`, `captions_locales`, `captions_download`, `captions_generate` (`thumbs/speech-<track>.wav` 16 kHz mono 16-bit from mic, else device_audio, else system_audio; `sc-companion transcribe`; cache `thumbs/transcript-v1-<track>-<locale>.json`; WAV deleted; `captions-progress`/`captions-ready`), `captions_apply` (one undo step), `captions_remove`; `{"available": false}` off the Mac; helper `download --locale L` (ADR-079); `CaptionsPanel.svelte` beside Remove Silences… (Mac only). Verified: `cargo test --locked -p simple-capture-app captions::` 7 passed with `SC_CAPTIONS_FAKE` (generate, apply, undo restores the previous document in one step, edited caption keeps `caption`, remove, regenerate after a cut from the cache, WAV format, phone-made captions read as captioned); `swift test --package-path apple/SimpleCaptureKit --filter SpeechCommandsTests` 7 passed; `pnpm --dir ui test` (mock flow) and `pnpm --dir ui check` pass; `just ci-local-fast`. A real speech-model run is Gate D7
- [x] D7.4 Docs (`companion/d7-3`): `docs/MANUAL_TEST.md` §10j Captions CP0 to CP8; README feature line and platform-table row; `docs/PRIVACY.md` Captions paragraph (macOS may download a speech model from Apple; audio is never sent). The D6.4 network wording is untouched
- [x] D8.1 Release support: the `docs/PRIVACY.md` "iPhone and iPad" section is written (`companion/d6-4`, with D6.4's README, PRIVACY, About text and LICENSES wording; it mirrors the iOS repo's PRIVACY.md of 2026-12-04, release branch b27d0d3) and was merged with #51 on 2026-12-05; `docs/RELEASING.md` has an "iPhone and iPad" section; `python3 -I scripts/asc/test_asc.py` 74 passed, 3 of them new (`SharedRecord`: next-build, prepare and submit ignore iOS versions, builds and reviews). The new test found a bug, now fixed: an iOS upload raised the Mac's next build number
- [ ] D9.1 iCloud outbox (optional)
- [x] Owner request 2026-12-03, Copy to Mac both ways (`companion/link-push`, ADR-074, extends G.5/G.6): features `exports` and `push` in SCLink (`ExportProvider`, `LinkReceiver`, `StagingInbox`, `LinkClient.exports/pullExport/push`), `sc-companion` `exports`/`pull_export`/`push`, `sc-link-fixture --exports`; `swift test --package-path apple/SimpleCaptureKit` 105 passed (20 new, loopback only) and `cargo test --locked -p simple-capture-helpers --test companion_link` 2 passed against the built helpers
- [x] Owner request 2026-12-03, every Apple device copies with every other (`companion/peers`, ADR-076, extends G.5/G.6, replaces trap 27 for `network.server`): mutual pairing (sealed X25519 exchange, `pair_key`), typed `SCPAIR2` codes only (no QR code anywhere, owner 2026-12-03), roles and ids in `hello`, the Mac serving its Library (`serve_start`/`serve_stop`, `received`/`received_done`) and entering codes (`pair_enter`), `link_serve`/`link_pair_enter` and the sheet's "Your devices", "Let other devices copy with this Mac", "Pair a Device…" and "Enter a Code…"; `network.server` in both app entitlement files (owner-approved). Verified: `swift test --package-path apple/SimpleCaptureKit`, `cargo test --locked -p simple-capture-app link::` (second helper copies from and sends to the serving Mac), `pnpm --dir ui test`, `scripts/mas-check.sh --entitlements`; manual cases DL16 to DL22. Gate D6 stays open
- [x] Owner request 2026-12-03, AirDrop and the share sheet without pairing (`companion/airdrop`, ADR-077): `.sc` declared as the `com.simplecapture.project` document package (Editor, Owner) in `app/macos/Info.bundle.plist`; opening one lands it with the "Add from folder…" path; Share… (NSSharingServicePicker through `objc.rs`) in the Library footer and the export toast, macOS only. Verified: `cargo test --locked -p simple-capture-app document::`, `scripts/mas-check.sh --entitlements` (doc type checked, fails on a wrong rank), `pnpm --dir ui test`; manual cases DL23 to DL27
- [x] Owner request 2026-12-03, general review, Mac side (`companion/review`, ADR-078): received and fetched videos land in the Library folder (dedupe by content, Show in Finder, Save…); one vocabulary with the phone ("Your Devices", "Show a Code…", "Copy Here", "Send to Device…", "Let Other Devices Copy with This Mac"); `.scpair` pairing files (`com.simplecapture.pairing`) open Your Devices and pair, Show a Code… offers Send Code with AirDrop…, Enter a Code… takes a paste; "Keep sharing while simple-capture is open" (on by default since ADR-081). Verified: `cargo test --locked -p simple-capture-app link:: document::`, `swift test --package-path apple/SimpleCaptureKit`, `pnpm --dir ui test`, `scripts/mas-check.sh --entitlements`; manual cases DL28 to DL33
- [x] Owner decisions 2026-12-03, Handoff and kept sharing (`companion/handoff`, ADR-081, replaces trap 29 for kept sharing): "Keep sharing while simple-capture is open" on by default (serves from launch; one-time recorder note and a Permissions line explain the Local Network prompt; `link_status`); Handoff activity `com.simplecapture.project` (`NSUserActivityTypes`, advertised while the editor has a project, continued through the app delegate hook in `objc.rs`: open the Library's copy, else pull from a paired sender with progress in Your Devices, else "Pair <name> in Your Devices…"); `sc-companion identity`. Verified: `cargo test --locked -p simple-capture-app handoff:: link::`, `swift test --package-path apple/SimpleCaptureKit`, `pnpm --dir ui test`; manual cases HO1 to HO5 need the owner's signed bundle
- [x] Owner request 2026-12-04, phone as a synced microphone and camera, part D5 (`companion/d5-clock-capture`, ADR-086): `sc_core::clocksync` (bursts, least-delayed ping, weighted fit, one robust refit, skew rules, inverse), `sc_core::remote_capture` (`CaptureManifest` with golden `crates/core/tests/fixtures/capture_v1.json`, `RemoteCapture` in `recording.remote_captures`, `merge_capture` with rollback). Verified: `cargo test -p simple-capture-core clocksync remote_capture`, `cargo test -p simple-capture-player --test remote_capture` (the spec's record-level test; under `crates/player/tests` because it plays the timeline and `sc_player` links Skia, which the fast CI job that tests `sc_record` does not build)
- [x] Owner request 2026-12-04, phone as a synced microphone and camera, part D7 (`companion/d7-recorder-hooks`, ADR-086): `RecordRequest.{keys_without_camera, remote}`, `Session::pause`/`resume` return the host instant, `Session::start_host_ns()`, `RecorderSettings.{phone_camera, phone_mic}`; existing callers pass `false`/empty. Verified: `cargo test -p simple-capture-record --test session_synthetic` (pause instants, keys without a camera recorded and recovered), `cargo test -p simple-capture-player --test remote_capture` (now through the real hooks), `cargo test -p simple-capture-app settings`
- [x] Owner request 2026-12-04, phone as a synced microphone and camera, part D6 (`companion/d6-capture-protocol`, #40, ADR-086): the capture protocol in SCLink (`cap_*` messages, timed `ping`/`pong`, `HostClock`, `CaptureProvider`, TXT `cap`, `sc-link-fixture --capture`). Verified: `swift test --package-path apple/SimpleCaptureKit` (golden bytes, `HostClock` against `CMClockGetHostTimeClock`, loopback `CaptureTests`, the fixture binary with `--capture`)
- [x] Owner request 2026-12-04, phone as a synced microphone and camera, part D8 (`companion/d8-capture-orchestration`, ADR-086): the helper's capture link per phone (`CaptureLink`: queued commands, 2 s polls, 8-ping bursts at arm, every 15 s and before the stop, 3 s reconnects), the app's `Capture` per phone (refit → `cap_sync`, `.sync/<device>.jsonl`, replay on reconnect, copy into `.sync/cap-<session>.part` and `merge_capture`, Reload while the editor has the project), the recorder's start, pause, resume, stop and discard instants, the refusal of a start with a phone that is not ready, the 7-day launch scan. Verified: `cargo test -p simple-capture-app capture` (fake helper: `link::mac::capture_lines::*`, `capture::tests::*`; with the release helper built, `link::loopback::a_phone_records_for_a_recording_and_lands_in_it` against `sc-link-fixture --capture`), `swift test --package-path apple/SimpleCaptureKit` (`CaptureLinkTests`)
- [x] Owner request 2026-12-04, phone as a synced microphone and camera, part D9 (`companion/d9-capture-ui`, ADR-086): phones in the Panel's Camera and Microphone menus with a status line, "Record without <iPhone>" on a refused start, the bar's phone chip, "Adding <iPhone>'s recording…" in the Saved window and the editor, the editor's Reload; MANUAL_TEST DC1 to DC11 for the device gate. Verified: `pnpm --dir ui test` (`tests/capture.test.ts`), `pnpm --dir ui check`. Left: the Preview window's placeholder box for a phone camera
- [x] Owner request 2026-12-04, one look with the phone app (`companion/design-align`, ADR-087, iOS ADR-072): inspector tabs Clip, Text, Camera, Frame, Audio; Damaged badges red; `text`, `blur` and `devices` icons; Playback and Timeline menus with the phone's names and keys, shown but not taken (keys stay with the editor and its text-field guard), enabled while the editor is focused; timeline lanes Text, Blur, Screen, Camera; MANUAL_TEST §10k UX1 to UX10. Verified: `cargo test -p simple-capture-app appmenu objc`, `pnpm --dir ui test` (`tests/editorkeys.test.ts`), `pnpm --dir ui check`
- [x] Owner request 2026-12-04, phone as a synced microphone and camera, part D10 (`companion/d10-phone-preview`, ADR-088): the phone camera's bubble in the Preview window like a Mac camera's, with a live low-rate picture (`cap_preview`/`cap_preview_ok`, feature `capture_preview`, `CaptureProvider.offersPreview`/`preview` with defaults; the helper's `CapturePreview` on its own connection, `cap_preview`/`cap_preview_none` events), the placeholder ("<iPhone> camera", "No picture" when lost), and the editor's stand-in between Stop and the merge. Verified: `swift test --package-path apple/SimpleCaptureKit`, `cargo test -p simple-capture-app` (`phone_cam`, `stage::phone_tests`, `capture_lines`, the loopback with the release helper), `cargo test -p simple-capture-player --test remote_capture`, `pnpm --dir ui test`; device checks MANUAL_TEST DC12 to DC15 (the iPhone side of `cap_preview` is an iOS task)
- [x] Device-link review, part 1 (`companion/link-progress`, ADR-091): progress where items are served (`LinkServerEvent.transferProgress`/`transferEnded`, `ServedTransfer`, `TransferRate`; the helper's `serve_progress`/`serve_ended`; `sharing.transfers` and `link-serve-progress` in the app; rows with time left in Your Devices), hashing while copying (`LinkClient.get`/`pullExport`, `StagingInbox`), `push(kind:source:hashes:progress:)`. Verified: `swift test --package-path apple/SimpleCaptureKit` (`ServedProgressTests`, `ServeAndEnterTests`), `cargo test --locked -p simple-capture-app served`, `pnpm --dir ui test`; device checks LR11 to LR14. Stopped for the owner: link keys in the Keychain (see Questions)
- [x] Device-link review, part 2 (`companion/link-pair-keys`, ADR-091 update): a key for each pair (feature `pair_keys`: `pair.features`, `pair_ok.key_id`, `pair_done.confirm`; identity `sc-link-2.<key id>`; `hello.key_id`/`key_proof` bound to the TLS exporter; resumption off), `LinkServer.setKeys`, `PeerStore.serverKeys`, `LinkCredential`; Forget revokes and closes; old-way devices keep the link key until the last goes, then it is retired and replaced. Owner rule 2026-12-04 (every version works with every other) added to CLAUDE.md and ADR-091; Your Devices marks devices paired the old way under Forget. Verified: `swift test --package-path apple/SimpleCaptureKit` (`PairKeyTests`, `CompatibilityTests`, `ServeAndEnterTests`, golden bytes), `pnpm --dir ui test`, `cargo test --locked -p simple-capture-app loopback` and `-p simple-capture-helpers --test companion_link` with the release helper; device checks LR15 to LR18
- [x] Renamed devices (`companion/link-peer-names`, ADR-091 update): the Mac keeps a paired device's new `device_name` and model from `hello_ok` and `hello` (pair-key devices only from a proven connection) and lists it at once. Verified: `swift test --package-path apple/SimpleCaptureKit` (three new tests)
- [x] Owner request 2026-12-04, two leftovers of ADR-088 (`companion/preview-tidy`, ADR-089): the editor's stand-in for a phone camera carries the Preview window's words ("<iPhone> camera", "No picture" when lost; shared `PhoneBubbleLabel.svelte`), and the Preview window shows the recording's own camera, so "Record without <iPhone>" shows no phone bubble while the choice stays for the next recording (`stage-take`). Verified: `cargo test -p simple-capture-app` (`preview::bubble_tests`, `capture::tests::a_recording_without_the_camera_phone_lists_no_phone_camera`, `editor_render::tests`), `cargo test -p simple-capture-player --test remote_capture`, `pnpm --dir ui test`, `pnpm --dir ui check`; device checks MANUAL_TEST DC16, DC17
- [x] Release prep 2026-12-04, shared store fields and the Mac listing (`companion/store-fields`, ADR-093, replaces A.3's "Before M11" subtitle step and trap 33's rule): the subtitle "Screen Recorder & Editor" stays (the phone records the screen since iOS ADR-058); categories, age rating and privacy URL checked against both apps, unchanged; Mac description (phone as input, remote, markers, camera takes, captions, Your Devices, AirDrop, Handoff), keywords (+captions), App Review notes ("never connects to the internet", Local Network prompt, `network.server`, Your Devices, sharing, captions, `sc-companion`) and CHANGELOG `## 0.2.0 (unreleased)` as What's New; `appstore/check.py` bans "no network"/"no networking" and requires "never connects to the internet" in the notes (D6.4's store half). Verified: `python3 -I appstore/check.py`, `--version 0.2.0`, `python3 -I scripts/asc/asc.py check-metadata`, `python3 -I scripts/asc/test_asc.py` (3 new tests). Screenshots and previews still show the look before ADR-087
- [x] Owner answer 2026-12-05 to the ADR-091 keys question, (d) (`companion/link-backup-exclude`, ADR-094): `<data>/link` is left out of backups (`LocalDevice.prepare(stateDir:)` sets `isExcludedFromBackup` when the helper starts, on `identity` and before each key write); with it, the Export sheet's Size menu lists "Long side 1920" for the vertical destination instead of showing blank (`sizeOptions` in `ui/src/lib/exporting.ts`, as iOS). Verified: `swift test --package-path apple/SimpleCaptureKit` (`testStateFolderIsLeftOutOfBackups`), `pnpm --dir ui test` (Size menu test), `just ci-local-fast`; device check DL34

| ★ Gate | Needs | Result |
|---|---|---|
| D1 | `main` after D1.3; Mac app smoke test | open |
| D2 | SPEC wording PR | open |
| D3 | Spike P3 and P5 on this Mac | open |
| D6 | iPhone with the M9 build | open |
| D7 | macOS 26 captions run | open |
| D9 | iCloud owner steps | open |
| Capture (ADR-086) | MANUAL_TEST DC1 to DC11 with an iPhone build that has the phone side (iOS I3 to I5) | open |

**Gate D3 owner steps** (spike branch `spike/companion`; ADR-071 has the agent-run results P1, P2,
P4 and P6). Run in Terminal, in a separate worktree so `main` stays untouched:

```
cd ~/Documents/Development/simple-capture
git fetch origin
git worktree add .worktrees/spike-d3 origin/spike/companion
cd .worktrees/spike-d3
mkdir -p third_party && ln -s ../../../third_party/out third_party/out
pnpm --dir ui install --frozen-lockfile
```

*P3, Local Network prompt from the sandboxed bundle.*

1. `scripts/local-bundle.sh` (builds the helper, bundles it with the two D6.1 Info.plist keys
   and signs with your usual identity). It prints the app path,
   `target/skia/release/bundle/macos/simple-capture.app`.
2. In a second Terminal window: `dns-sd -R Spike _simplecapture._tcp local 50000` and leave it
   running.
3. Quit simple-capture if it is running (menu bar icon > Quit).
4. `open -n -g --env SC_SPIKE_PROBE_LINK=1 target/skia/release/bundle/macos/simple-capture.app`
5. Pass if the Local Network prompt names simple-capture. Press Allow.
6. `grep 'spike:' ~/Library/Containers/com.simplecapture.desktop/Data/Library/Application\ Support/com.simplecapture.desktop/logs/simple-capture-app.log | tail`
   Pass if it shows `spike: probe-link: state ready` and `spike: probe-link: found Spike id=- pair=0 v=-`.
   No `spike: started` line means the `--env` switch did not reach the app; tell the next session
   (starting the binary from Terminal instead would make Terminal the program that asks).
7. Quit simple-capture. Turn simple-capture off under System Settings > Privacy & Security >
   Local Network. Repeat step 4, wait five seconds, repeat step 6. Pass if the newest lines show
   `spike: probe-link: state denied` (`state failed …` or no `state` line at all is a fail: the
   helper did not report the denial).
8. Turn simple-capture back on under Local Network if you want the decision kept for D6. Stop
   `dns-sd` with Ctrl-C.

*P5, on-device speech without a permission prompt.* The en-US model files are on this Mac
(`SpeechTranscriber.installedLocales` lists them) but not reserved for the helper, so the agent
stopped before any download.

1. `swift build -c release --arch arm64 --product sc-companion --package-path apple/SimpleCaptureKit`
2. `say -o /tmp/p5.aiff "Hello from simple capture. This is a test of on device captions."`
3. `afconvert -f WAVE -d LEI16@16000 -c 1 /tmp/p5.aiff /tmp/p5.wav`
4. `apple/SimpleCaptureKit/.build/release/sc-companion probe-speech --wav /tmp/p5.wav --download`
   (reserves en-US with AssetInventory and installs the model from Apple; your audio is not sent).
5. Pass if it prints `model en-US installed` (or download progress, then that line), then one line
   per word with start and end seconds, and no permission prompt appears. A prompt is a fail: stop
   (D3 says captions then need `NSSpeechRecognitionUsageDescription`).
6. For D7.2's hand run, on branch `companion/d7-2-helper`:
   `apple/SimpleCaptureKit/.build/release/sc-companion transcribe --wav /tmp/p5.wav --locale en-US --out /tmp/p5.json; cat /tmp/p5.json`
   and paste both outputs into that pull request.

Afterwards: `cd ../.. && git worktree remove --force .worktrees/spike-d3`.

**Gate D7 owner steps** (after `companion/d7-3` merges, on macOS 26): `scripts/local-bundle.sh`,
open the bundle, then run `docs/MANUAL_TEST.md` §10j CP0 to CP8. CP1 is the first time the app
asks macOS for a speech model (Download from Apple); CP2 is the first real recognition run. If
CP2 says the model is not on this Mac right after CP1 succeeded, the reservation made by
`sc-companion download` did not carry over to `transcribe`: note it under Questions.

Engine pins for the iOS repo (merge SHAs on `main`):

| Pin | SHA |
|---|---|
| Engine pin for iOS M0 | — |
| Engine pin for iOS M9 | — |

Questions for the owner (companion):

- D5.3: proved once on hosted Windows with the shipped helper (2026-12-24), without a new
  dependency. Should `ci.yml` do it on every pull request? It would need an FFmpeg there.
- ADR-078: should "Keep sharing while simple-capture is open" be on by default? Answered yes by
  the owner (2026-12-03); done in ADR-081.
- ADR-091: the Mac's link keys (its own and each paired device's) are 0600 files in the app's
  data folder, which Time Machine backs up. Keychain items with this-device-only accessibility
  need the data-protection keychain, which on macOS needs an application identifier or
  `keychain-access-groups` entitlement in the process that holds the keys; that process is
  `sc-companion`, an inheriting helper that may carry only `app-sandbox` + `inherit`. Options:
  (a) give the helper its own entitlements (not inheriting: its own sandbox keys, application
  identifier and keychain group, plus a provisioning profile for the direct build); (b) keep keys
  in the app process with the identifier in `entitlements.plist` (breaks G.5's "keys never pass
  through Rust"); (c) use the login keychain without those guarantees (it is backed up too and
  asks for access whenever the helper's signature changes); (d) exclude `<data>/link` from
  Time Machine with `NSURLIsExcludedFromBackupKey` (no entitlement; keys stay files). Which one? Answered
  (d) by the owner (2026-12-05); done in ADR-094.

## Camera takes (2026-12-03, ADR-080)

- [x] More selfie recordings, recorded in the editor (branch `editor/camera-takes`): data model
  (`Track.take`, `Clip.source`, an overlay per take), `add_camera_take` edit op and the shared
  entry points in `crates/core/src/takes.rs`, player/export pictures and microphone gating,
  silence and captions, waveforms and thumbnails, the Mac "Record Camera…" panel. Verified with
  `cargo test -p simple-capture-core takes::`, `-p simple-capture-player --test takes`,
  `-p simple-capture-record --test camera_take`, `-p simple-capture-app editor_take::
  editor_media::`, `pnpm --dir ui test` (`takes.test.ts`) and `just ci-local-fast`. Live camera
  capture, sync and the iPhone port are open: MANUAL_TEST CT1–CT14 (owner)

## After M7: the owner's requests (2026-11-21, ADR-050)

| Feature | Where to try it | Verified here |
|---|---|---|
| Record modes: Screen, Screen + Camera, Camera Only; switch to or from the camera mid-recording | MANUAL_TEST R12–R14 | driver flow 21 live (14/14), synthetic recorder tests, panel in the browser |
| Rename from the Library, the editor title and the summary; the folder follows | Y9–Y11 | folder rename tests, Library rename in the browser |
| Library: sort, ⌘/⇧-click and ⌘A selection, Move N to Trash | Y12 | sort and selection tests, browser |
| Export destinations (Email under 18 MB, Slack & Teams, YouTube, Reels/Shorts, GIF) and Size Limit | §10e | size-limit export tests |
| Mic level in the recording bar | R9 | driver flow 20 (64 levels in 4.5 s) |
| Remove Silences | E18–E20 | silence and delete_ranges tests; driver flow 22 live on a real recording |
| Blur and black boxes | E21–E25 | GPU = CPU exactly; export test; driver flow 22 exports a black box over the real screen |
| Customizable shortcuts | R15–R17 | driver flow 23 (registration, clash, bare key refused, clear) |
| Windows: Media Foundation tracks (experimental) | TESTING_ON_WINDOWS_LINUX.md | round trips on GitHub's Windows runner |
| Linux: GStreamer screen track (experimental) | TESTING_ON_WINDOWS_LINUX.md | round trip in tools/linux-dev and on GitHub's Ubuntu runner |
| NVENC in the Linux and Windows helpers | — | `package` run 44958418772 built every installer with it; the Linux helper lists h264_nvenc/hevc_nvenc and links only system libraries; no NVIDIA GPU here to run it |

Independent reviews of the new code ran before handing over; their verified findings were fixed
(see the commits after "Guide for testing").

## M3–M7 build-out (2026-11-21)

| Milestone | What is in it | ADR | Hands-on script |
|---|---|---|---|
| M3 editor | timeline, every edit with undo/redo, speed with kept pitch, playback across cuts, camera keyframes, audio mix, frame/background, autosave, export of the edit | 045 | MANUAL_TEST §10c |
| M4 text | 13 bundled families + system fonts, colour emoji, styles, boxes, gradients, animations, on-preview editing | 046 | §10d |
| M5 export | MP4/MOV/WebM/GIF/WebP, Best/Fast encoders, quality tiers and custom, fps per format, sizes, presets, estimates, Copy/Open | 047 | §10e |
| M6 Windows/Linux | Windows and Linux backends, helper tracks, our own Windows/Linux helpers, package workflow, self-test and Diagnostics | 048 | §13, §10g |
| M7 polish | pause/resume, Restart, countdown, global shortcuts, Library, Trash, About/licenses, mic meter, stats overlay, export-after-recording, delete-raw-after-export, README | 049 | §10f, §10g |

**Verified here (macOS 26, M3 Pro):** the workspace tests and clippy; UI checks and 51 UI tests;
live app-driver flows 01, 17 (editor, text, MP4/GIF/WebM exports from the sheet: 23/23), 18
(self-test from the app: 7/7), 19 (Library posters) and 20 (pause: a 1.5 s pause cut into two
clips); `simple-capture --self-test` 7/7 including a real 2 s capture; x264 Best beats
VideoToolbox Fast on SSIM at a smaller size on a text-heavy clip (0.9365 at 134 KB vs 0.9341 at
233 KB). Every recording the agent made was deleted after its checks.

**Verified in CI and containers:** the Windows backend builds and runs its tests on GitHub's
Windows runner; the Linux backend on Ubuntu and in `tools/linux-dev` (PipeWire frames from a
test source). The Linux and Windows FFmpeg helpers build from the pinned sources with networking
off and link only system libraries; both pass the helper-track round trip on GitHub's Ubuntu and
Windows runners. The first `package` run (44939780618) built every installer: `Simple
Capture_0.1.0_aarch64.dmg` (37 MB), `…_x64-setup.exe` (32 MB), `…_x64_en-US.msi` (43 MB),
`…_amd64.deb` and `…_amd64.AppImage`, plus the helper source archive.

**Editor open time on a 10-minute recording:** first frame 900 ms (definition of done: under
2 s), driver flow 24 on a generated 3024×1964 HEVC recording (no capture involved).

**Linux on a real machine (2026-11-27, branch `linux-testing`):** Ubuntu 26.04, GNOME 50 on
Wayland, Asahi on an M1 MacBook Air (aarch64, 16 KB pages). The whole workspace suite passes
(465 tests, GPU tests on Vulkan), the app starts with its tray, and in a headless sway session
(`tools/linux-dev/e2e.sh`) it records through the portal, opens the editor, and exports MP4, GIF
and WebM. Five Linux bugs were fixed on the way, among them a crash on every portal recording;
the findings and what is still open are in docs/TESTING_ON_WINDOWS_LINUX.md §7. Then on the real
GNOME desktop: the share dialog, restore without a dialog (Record to recording in about 200 ms),
native 2560×1600, camera, system audio and Wayland global shortcuts through the portal. Plans:
docs/KDE_TESTING.md and docs/LINUX_DISTRIBUTION.md.

**Not verified:** any physical Windows computer (a hosted one passed on 2026-12-24, see
docs/TESTING_ON_WINDOWS_LINUX.md §8); on Linux, KDE on a real desktop (only a headless
KWin session so far), and the Snap and Flatpak on a real desktop (both passed in a headless session
on 2026-12-24, §9 there); the mic level meter and the countdown by
eye (driver mode turns both off); installing and running the built installers; NVENC and VA-API
on real GPUs.

**30-minute soak (2026-11-21, release build, driver flow 16):** the main display (3024×1964),
camera, mic and system audio for 1800.1 s: 0 dropped frames or samples on every track, no writer
stalls or gaps; the app held 78–91 MB while recording (85 MB in the second quarter, 81 MB in the
last; 208 MB peak during the export) at 33% of one core on average (41% peak); the Preview stayed
native. The take opened in the editor in 344 ms and exported whole at 1080p (54,003 frames at
122 fps, 1800.15 s long). The Preview then drew 23.5 of the camera's 30 fps; fixed (28.4 fps,
flow 25).

### Owner decisions needed
1. **Windows records with Media Foundation and Linux's screen track goes through GStreamer, both
   experimental** (ADR-050; the owner ships the Windows and Linux builds as experimental,
   2026-11-24). Older recordings and any file these cannot open still go through the
   helper; `SC_MEDIA=helper` switches back. Untested on a real desktop until you try them
   (docs/TESTING_ON_WINDOWS_LINUX.md).
2. ⚑ **Linux records only what the system's share dialog picks** (displays and windows; no app or
   region sources), and hides our windows while recording (ADR-048).
3. **Pause keeps the paused time in the raw tracks and cuts it in the starting timeline**
   (ADR-049); recording time no longer subtracts pauses.
4. **Linux hardware encoding** goes through GStreamer (VA-API, NVENC) in the app and NVENC in the
   helper; the helper still has no VA-API (it would need libva to start).
5. **The package workflow runs on pull requests, version tags and manual runs** (owner, ok).

### Open items
- Carried: the Windows CI flake `stop_before_the_duration_ends_there`; Preview at ~24 fps while
  recording; camera A/V sync unmeasured (STATUS §3).
- The owner's own hands-on recording `~/Movies/Simple Capture/2026-11-20 15.35.33 Recording.sc`
  and its export `2026-11-20 15.35.33 Recording.mp4` were left in place.

## M2 ★ review (2026-11-20)

Plan: docs/M2_PLAN.md; owner answers: ADR-041; implementation decisions: ADR-042; owner change
after the first hands-on: ADR-043.

**Owner hands-on, M2 first pass (2026-11-20), and changes:**
- **Bubble plus preview window was confusing; the preview window is better.** The floating bubble
  is gone (ADR-043). One Preview window shows the composed output with the live camera for every
  source and frame, is where the camera is placed, opens with the panel and stays while recording,
  remembers its position, and never appears in recordings (live: 0 of 57 frames).
- **Control bar in the middle of the screen, not movable.** It now opens at the bottom centre of
  the recorded display, moves by its grip and remembers where it was put (live checks in flow 14).
- **Timer stuck at 0:00 on the bar and in the Saved window.** The bar only updated on state
  changes; it now ticks and re-syncs to the 1 Hz health events (the tray title too). The Saved
  window shows the project's duration.
- **"No way to export it as one video".** The owner's export
  (`2026-11-20 15.35.33 Recording.mp4`, 18.8 s, 3840×2160) does contain the screen, the camera
  composited where it was placed, and the mixed mic and system audio (the system audio track was
  silent in that recording; the mic peaks about −20 dBFS). The Saved window now lists what was
  recorded, says the export makes one video of it, and the button reads "Export video".

**Found and fixed before the second hands-on (2026-11-20)**, by the live driver flows and an
independent review of the branch (ADR-042 update, "review fixes"):
- The Preview page had no event permission, so panel edits never moved its dashed outline and
  handles (the picture did move). Flow 12 now checks the outline against the drawn camera.
- Moves made while recording slid across the whole idle time before them in the export; keys
  after a pause are now jumps, drags stay motion; the last drag position is always kept.
- After recording from the panel, the camera stayed on and the Preview stayed up.
- A recording that failed to start left the camera unusable until relaunch; an unplugged camera
  froze the Preview and was not reopened when plugged back in.
- Bar and Preview positions could be overwritten by the panel; panel edits could be reverted by
  out-of-order updates; the panel's little preview showed the previous camera edit; Rounded
  looked like Square; the export's first frame had no camera.
- The driver's summary ignored failures in flows 12 and 14.

**UI refresh (owner 2026-11-20, ADR-044):** every window now follows macOS conventions:
- system colours in light and dark, AppKit-sized controls and System Settings-style grouped forms;
- a red Record button with a summary of what will be recorded;
- a blurred HUD control bar and a popover-material source switcher (native `NSVisualEffectView`).

Checked on the build Mac in a live driver run (flows 01, 04 and 14: 26/26) and on window
screenshots.

**What M2 does.** A Preview window shows the composed output with the live camera (any shape,
size, position, zoom/pan, mirror, border, shadow) while the recorder panel is open or a recording
runs, and is where the camera is placed (ADR-043). Moves, resizes, shape changes and hiding during a recording become keyframes. The quick
export and the panel still draw the camera with the same compositor code as the Preview window. macOS
Video Effects button. One camera session serves preview and recording.

**Measured on the build Mac** (M3 Pro, macOS 26.7.2, LG 3840×1080 pt display at 2×, OBSBOT Tiny 2
at 1920×1080 30 fps):

| Check | Result | Source |
|---|---|---|
| Camera layer GPU vs CPU reference, every shape/option, RGBA and I420 | max difference 0 | `crates/render/tests/camera.rs` |
| Camera frames read in place from IOSurfaces vs uploaded, 420v and 420f | max difference 0 | `iosurface_camera_frames_match_uploaded_copies` |
| Geometry Rust vs TS, shared case table | all cases equal | `crates/geometry/tests/camera_cases.json` |
| Preview window: live frames, placement, camera edits, 9:16 (live, driver flow 12) | 25 fps (FaceTime HD), drawn by the native Metal layer; on screen in the bottom-right; edits arrive at once; a window screenshot shows the camera outline and handles on the drawn camera | `app/driver/flows/12-preview.txt` |
| Same, webview-frames fallback (`SC_PREVIEW=webview`) | 13/13 checks, 25 fps | flow 12 |
| Preview resize and outline (live, flow 12): resize to 720×480 pt, then compare the page with the renderer | drawable 1440×896 px = page viewport × 2; the page's camera outline is within 0.03 px of the drawn camera after a panel edit | flow 12 |
| Preview window absent from a display recording (live, flow 14) | 0 of 57 frames show it | `app/driver/flows/14-preview-capture.txt` |
| Keyframes while recording (live, flow 14; synthetic + recovery test) | start key at 0 plus the drag; journaled; rebuilt by recovery | flow 14, `camera_keys_are_recorded_journaled_and_recovered` |
| Export with the camera (unit + real CLI recording, 9:16) | camera drawn where the keys put it, hidden after a hide key; real export checked by eye | `export_camera.rs` |
| CPU, Preview window + panel shown, camera on (FaceTime HD, about 25 fps), **release**, native Metal layer (ADR-007) | app 17.5–17.9% + its WebKit processes 0.5–0.8% = **18.1–18.4% of one core** in three runs (plan budget: 15%) | CPU time over 15 s of a driver run, MacBook display |
| Same through webview frames (before the native layer) | app 20.5% + WebKit 9.0% = 29.5% (34.6% before the first 2026-11-20 cuts; 31.7% debug) | same |
| Same, camera off, release, native layer | **4.3%** (frames only when something changes) | same |
| Memory, Preview with the live camera for 2 min (release, 3,079 frames presented) | phys_footprint flat at 382–399 MB, RSS settles at about 135 MB: no per-frame growth | `footprint`/`ps` every 10 s |
| **30-minute soak** (M2 review item 8; release; display + FaceTime HD + mic + system audio; Preview shown; overnight 2026-11-21 01:20, commit 7e1dfc0) | 18/18: 1800.1 s; 0 dropped and 0 writer stalls on every track (camera 53,979 frames, screen 51,864); the Preview drawn natively throughout at 23.6–25.7 fps (camera 30); app CPU 35.5% average, 38.6% max of one core; RSS 145 → 89 MB; phys_footprint 387 → 390 MB (+0.08 MB/min) | `app/driver/run.sh 16-soak`, CPU and memory every 30 s |
| Same soak before the autorelease fix (two runs, 23:00 and 23:31) | 18/18 both, but phys_footprint grew 389 → 427 MB (+1.4 MB/min, linear). A/B runs of 6 min: Preview hidden 0 growth, Preview without camera +5 MB heap, Preview with camera +10 MB heap and +9 MB GPU. Cause: the Preview's render thread had no autorelease pool; renders and snapshots now drain one (7e1dfc0) | `footprint` by category at minutes 1 and 5 |
| Local CI (`ci-local-fast`, helpers and GPU required) | 394 Rust + 40 UI tests, 0 failures | |

**Not verified / open:**
- **The CPU budget is still missed with the camera on, by about 3 points** (about 18% release vs
  15%). WebKit is out of the per-frame path; what is left is macOS's camera pipeline (CoreMediaIO
  threads, about 5%), Metal's own command-queue threads, and wgpu's per-frame work on the stage
  thread (about 3.6%). A Preview capped below the camera's rate would close it.
- Native Preview layer: a live resize by hand and dragging to a display with another scale were
  not tried (a programmatic resize is checked in flow 12); photon latency was not measured.
  Windows and Linux still use webview frames (ADR-007).
- Real mouse interaction (camera drag and resize in the Preview, the bar's grip) was driven
  through commands, not real clicks; MANUAL_TEST §10b M1–M7 covers it.
- No A/V sync measurement of the camera (M1 gap remains).
- While recording, the Preview presents about 24 fps from a 30 fps camera (it keeps every frame
  when not recording); it never stalled in the soaks.
- Seen once on Windows CI (2026-11-21, `stop_before_the_duration_ends_there`): a stop that lands
  before the first segment has opened leaves that segment without an end time in the project. M1
  code; the re-run passed and it does not reproduce locally; to look at before M3.
- Keyframes are not editable until the M3 editor.
- The Preview refreshes the screen once a second (the camera is live).

M1 delivers (SPEC M1 line plus the 2026-11-19 additions): display, window, application, region and
system-picker sources; permission onboarding that never prompts by itself; separate crash-safe
tracks (screen as segments, camera, mic and system audio continuous); `project.json` v1, the journal
and the recovery scan; switching source while recording; the output canvas (Original, 16:9, 4:3,
1:1, 9:16) with solid, gradient and image backgrounds; a quick x264 MP4 export; capability probe v1;
the `simple-capture` CLI; the Tauri app with tray, recorder panel, overlays, floating bar and Saved
window; the sync, soak and kill tests; CI for macOS, Windows and Linux; docs/MANUAL_TEST.md.

**How the numbers here are sourced.** M1 was built by a team of agents in packages (docs/M1_PLAN.md
§8). Each package returned a report to the orchestrator; the reports are not stored in the repo, so
**§2 of this file is the in-repo record of every M1 number**, each naming its source as
[M1:<package>] (for example [M1:soak] = wp-soak-test) plus the local result file or commit where one
exists. Files under `target/` are gitignored and exist only on the build Mac. Every recording made
by an agent was deleted after its numbers were taken; nothing recorded is committed.

All numbers come from an Apple M3 Pro (Mac15,6, 18 GB, macOS 26.7.2, one 3024×1964 display at 2×
during the live M1 runs). **Nothing was measured on the base M1 8 GB target.**

**Owner hands-on, 2026-11-20 (first pass), and fixes:**
- **Crash on Record with an OBSBOT Tiny 2 camera.** The camera advertises 30 fps as exactly
  1000000/30000030 s; AVFoundation raised NSInvalidArgumentException for our rounded 1/30 s, and an
  Objective-C exception reaching Rust aborts the app. Fixed in 9ed2fe5: frame durations come from
  the device's own ranges, and `objc_try` turns Objective-C exceptions into errors across camera/mic
  setup and the AVAssetWriter create/start/finish calls. A review found one more raise of the same
  kind (a mic with 3–8 channels makes AVAssetWriterInput raise); such mics are now downmixed to
  stereo at capture. Live: all four cameras on the build Mac (OBSBOT, FaceTime HD, EOS Webcam
  Utility, iPhone) record at ~30 fps; a window recording with the OBSBOT camera and mic plus system
  audio writes all four tracks.
- **9:16 fit used the whole display for app sources.** An application source was captured as the
  whole display with only the app's windows drawn, so every aspect fitted the display width. Now
  cropped to the union of the app's windows at segment start (ADR-039, merge 324eabd). Live: a
  Finder app source recorded at 1840×872 instead of 7680×2160, and the 9:16 export fills the
  canvas width. Window sources were already window-sized. Preview sizes at 1x now match the
  recorded size for every source kind (e5b93af).

**Owner hands-on, 2026-11-20 (second pass), and fixes:**
- **Select region covered only the top part of the screen and could not select.** Overlays were
  moved, then resized; AppKit resizes around the bottom-left corner, so the window grew above the
  display. Now sized first, then placed (2360a18). The driver checks the overlay frames.
- **Pick window by clicking never picked a window; Windows/Apps lists held menu-bar items,
  Dock, Control Center and apps with nothing on screen.** The list included the WindowServer
  "Cursor" window, which is always under the pointer. Lists now hold only on-screen windows of
  regular apps (ADR-040): 37 → 12 windows and 10 → 7 apps on the build Mac.
- **9:16 showed side bars for a wide window.** Only the panel's preview box was wrong (fixed size,
  squashed to a square). A CLI 9:16 export of a 1920×949 pt window fills the full frame width, with
  stereo audio.
- **Simple Capture UI in the recording.** Most likely the unfiltered list (picking our own overlay
  or the Cursor window). The exclusion driver flow now also shows the recorder panel during a
  display recording. Our menu-bar icon is still captured in display recordings, like other apps'.
- **Camera not shown while recording, and not in the export.** By design for M1: the camera is
  recorded as its own track; the camera bubble and compositing are M2 (SPEC milestones).

---

## 1. M1 exit checklist (M1_PLAN §1), state on 2026-11-20

| # | Item | State | Evidence |
|---|---|---|---|
| 1 | `just run` under the dev host, no new prompt | **Met for agents** | `just run` printed SC_READY and SIGTERM exited 0 [M1:app-shell]; permissions read granted before and after every e2e and driver run, with status reads only [M1:e2e, M1:app-integration]. Caveat: early fixture launches from `~/Documents` probably raised a Documents-folder consent for an ad-hoc `sc-devtools` (§4, action 3). |
| 2 | Every source records; every switch path; segments tile; audio continuous; closed window = source lost | **Met, except paths that need a second display or the picker UI** | `just e2e`: 13 of 14 steps pass twice, step 11 (non-main display) skipped, one display [M1:e2e]. App driver: 82 of 82 checks, 11 flows, every switch path (bar, tray, ⌥⇧S + pick, region overlay, command) [M1:app-integration]. The system picker was configured and read back, never presented (it takes focus): MANUAL_TEST P1–P7. |
| 3 | Every aspect × background exports to a valid MP4; colour within 3/255 | **Met for validity and colour; the QuickTime look is the owner's** | 20 of 20 exports pass `validate` [M1:e2e step 13]; colour patches within 3/255 [M1:export tests]; look in QuickTime: MANUAL_TEST E2. |
| 4 | Kill tests recover; killed app recovers on launch; Quit/SIGTERM finalize | **Met** (loss bound is an owner question) | Live 12 of 12 kills recover and export; CI `kill_synth` 6 of 6 [M1:kill-recovery-test, merge 76426a6]; driver: `kill -9` → `recovered`, Quit and SIGTERM → `finalized` [M1:app-integration]. Loss per track up to 1.076 s with 1 s fragments (ADR-008, §4). |
| 5 | Sync at start, after each switch, at end; system audio, mic, camera | **Partly met** | System audio: median −10.2 ms, 27 of 30 events within ±33 ms; no fixed compensation (ADR-011). **Mic and camera not measured**: the output was muted and the room dark [M1:sync-test]. Owner rerun (§4). Sync across pauses is M7. |
| 6 | 30-minute soak decides ADR-010 | **Met** | Agent run on the real screen, camera, mic and system audio: every threshold passed; **no frame copy** [M1:soak, `target/soak/20261120-000343/summary.md`]. Mic end sync n/a (mic did not hear the beep). |
| 7 | CI green on all three OSes | **Met** | GitHub run 44719974664 (m1, 2026-11-20): all 8 jobs pass: ui, licenses, fast and full on macos-15, ubuntu-24.04 and windows-2025. Windows needed the stale-lock fix at close-out; the Windows Skia FreeType build passed in this run but failed in earlier ones (STL1000), so watch it (§3 item 2). |
| 8 | cargo-deny, pnpm licences, no networking, approved deps only | **Met** | `licenses` job green in runs 44695891492, 44705677113 and 44710191597; `netcheck: ok`; Cargo.lock unchanged since the scaffold (LICENSES §10). |
| 9 | Release bundle built and inspected, not launched | **Met** | App and both helpers signed `adhoc,runtime`; both entitlements; three usage strings [M1:app-shell]. |
| 10 | MANUAL_TEST; STATUS, DECISIONS, ARCHITECTURE updated | **Met** | docs/MANUAL_TEST.md (53 owner steps) [M1:manual-test]; this update (ADR-037, ADR-038 and M1 updates to ADR-008/009/010/011/018/022/024/028/031/034/035). |

---

## 2. M1 measured results

### 2.1 Soak, 30 minutes (ADR-010 decision run)

Source: [M1:soak], `target/soak/20261120-000343/summary.md` (2026-11-20 00:03, debug build, deps at
opt-level 3). Display 3024×1964 at 2×, 30 fps, default camera (FaceTime HD), default mic, system
audio All; switches display ↔ window every 5 min (segments s0–s5, 0 switch failures).

| Measure | Threshold (M1_PLAN §1 item 6) | Result |
|---|---|---|
| Screen drops | < 0.5 % | 0 of 52,581 frames (0.000 %); writer not ready 0 |
| Longest screen stall / lowest 10 s rate | – | 0.0 s / 28.1 fps |
| RSS growth from minute 2 | ≤ 50 MB | 73.3 → 47.9 MB (−25.5 MB, slope −0.83 MB/min), peak 78.4 MB |
| StreamStopped / source lost | 0 | 0 / 0 |
| End sync, system audio vs screen | change within 33.3 ms | −21.1 ms (start +26.8 ms, end +5.6 ms; 5-flash bursts) |
| End sync, mic vs screen | within 33.3 ms | not measured (mic did not hear the beep) |
| Audio drift, count-based vs host time | reported | mic 0.0 ms, system audio 0.0 ms; 0 gaps, 0 overlaps |
| Camera | – | 53,975 frames, 0 dropped |
| CPU, average / max of one core | – | simple-capture 26.8 / 36.1 %, replayd 3.8 / 4.8 %, VTEncoderXPCService 6.5 / 7.4 % |

Minor open item: the mic's `health.frames` was 13,824 samples (+288 ms) above duration × rate, while
its file was exactly 1800.0 s; not growing with run length [M1:soak].

### 2.2 Switching

| Measure | Result | Source |
|---|---|---|
| Request → cut, live (two runs) | display→window 146.3 / 142.4 ms; window→region 112.7 / 114.5 ms; region→display 114.0 / 130.2 ms (target 500 ms) | [M1:e2e] run 5, `target/e2e/report-20261119-232627.json`, `…232905.json` |
| Recorded gap, last old → first new frame | 5.6–41.6 ms | same |
| Trailing frames dropped per switch | 1 | same |
| Peak RSS, two native-size streams overlapping | 48.3 / 47.3 MB | same (`ps` every 200 ms) |
| Switch to a static window (SC-STATIC) | 149.3 / 151.9 ms | [M1:e2e] step 8 |
| Wrong-content frames | 0 in 5 runs (55–111 frames each) | [M1:mac-sck] |
| Gap at the new stream's first frame vs best point in the overlap | > 34 ms in 6 of 15 switches (worst 41.7 ms); best point 0–20.8 ms | [M1:mac-sck] |
| `switch_begin` → `segment_prepare`; `segment_prepare` → cut (real writer, synthetic source, median / max) | 4.0 / 11.4 ms; 60.2 / 88.5 ms | [M1:record-session], `session_macos` |
| Synthetic stop-then-start gap | 64 ms | same |
| Source lost after a window closes | about 80 ms (watcher; SCK gives no error) | [M1:mac-sck]; e2e: lost 4.13 s, last s0 frame 4.09 s [M1:e2e] |
| App mode filter change (`follow_app`) | 144–178 ms; 76–95 ms audio timestamp hole, filled | [M1:mac-sck] |

### 2.3 Sources and capture

| Measure | Result | Source |
|---|---|---|
| First-frame latency | display 158 ms, window 63 ms, application 347 ms, regions 161–360 ms | [M1:mac-sck] final live run |
| Regions by `sourceRect` | 617×283.5 pt → 1234×566 px; 1121×641 px → 1120×640 px; 1×1 pt → 2×2 px; content correct | [M1:mac-sck], [M1:e2e] step 4 |
| Application capture, second window opened mid-recording | picked up after 66–77 ms | [M1:mac-sck]; e2e step 3 |
| Hidden-then-shown own window | excluded, 9 of 9 frames; a window created after start visible until `update_exclusions` (82–105 ms) | [M1:mac-sck] |
| Own test window in recordings | absent from 963 checked frames | [M1:e2e] step 12 |
| Tray menu in display recordings | 0, 0 and 1 frame in three runs (was 9 of 9 before the background refresh) | [M1:app-integration], `target/app-driver/20261119-230228/report.json` |
| `--fps 60` delivered | 52.3 / 51.6 fps native 3024×1964; 52.5 / 50.8 fps at 1× | [M1:e2e] step 9 |
| Camera (live) | 1920×1080 420v 30.0 fps, start 1176 ms, worst delivery latency 112 ms | [M1:mac-av] |
| Mic (live) | 48 kHz mono f32, worst latency 140 ms | [M1:mac-av] |
| Devices listed | 4 cameras (incl. Continuity and Desk View), 4 mics | [M1:mac-av] |

### 2.4 Sync

| Measure | Result | Source |
|---|---|---|
| Video → system audio, final 3 runs | median −10.2 ms (min −41.1, max +8.5); 27 of 30 within ±33 ms; per run −26.4, −4.8, −3.1 ms | [M1:sync-test] 2nd attempt, `target/sync/20261120-005228/` |
| By phase (median, within ±33 ms) | start −13.9 (5/6); after switch 1 (window) −14.6 (5/6); after switch 2 (display) −10.2 (6/6); end −5.5 (6/6) | same |
| Earlier sets | median −15.6 ms (28/30); −6.8 ms (30/30) | [M1:sync-test] 1st attempt |
| issue → system audio | stable within a run; about +0.5 ms in one run and about +19.5 ms in every other | both attempts |
| issue → video (stimulus display latency) | median +23.5 ms, range 10.8–48.6 ms | 2nd attempt |
| Mic | heard 0 of 30 beeps (output muted: `osascript` read `muted:true`) | 2nd attempt |
| Camera | 0 of 6 full-screen events above the noise floor (largest step 0.02 levels, dark room); one earlier low-confidence onset about 108 ms after issue | both attempts |
| Recommendation | no fixed system-audio compensation (ADR-011) | – |

### 2.5 Crash safety

| Measure | Result | Source |
|---|---|---|
| Live kills (plain 6 s, after `switch_begin`, after `segment_prepare`, after `segment_open`; 3 runs each) | 12 of 12 recover, files decode, exports validate at 740×480 | [M1:kill-recovery-test] 2nd attempt, with the empty-file rule (merge 76426a6) |
| Loss per track, live, `fragment_interval_s = 1.0` | up to 1.056 s (2nd attempt), 1.076 s (1st); 14 of 21 measurements over 1 s | same |
| CI kill tests (`kill_synth`, synthetic) | 6 of 6, ≤ 1 s loss, about 2–3 s wall | same |
| SIGKILLed writer unit test | screen 0.53 s, mic 0.57 s lost | [M1:mac-av] |
| Recovery unit tests | 13 synthetic tests | [M1:record-recovery] |

### 2.6 Export, probe and render

| Measure | Result | Source |
|---|---|---|
| Quick export 1920×1080, 30 s at 30 fps | 5.20 s, 173.1 fps, 5.77× realtime | [M1:export], `export_bench`, synthetic frames |
| Quick export 3840×2160, 30 s | 13.85 s, 65.0 fps, 2.17× | same |
| x264 7680×2160, 10 s | 11.18 s, 26.8 fps, 0.89× (why quick export caps at 3840, Q6) | same |
| Reference export of a real 10 s 3024×1964 recording | 4.07–4.3 s | [M1:e2e] step 1 |
| Probe v1, HEVC 60 fps | native 3024×1964 117.9 fps (60 allowed, threshold 78); 1× 1512×982 386.8 fps | [M1:export], `simple-capture probe --refresh` |
| `h264_videotoolbox -allow_sw 0` | opens at 3840 and 4096 ×2160, fails at 4098 | same |
| HEVC `encode_benchmark` 1920×1080, 60 frames | 129.3 fps (short run, includes setup) | [M1:mac-av] |
| Compositor GPU vs CPU | max 0, mean 0 (bit-identical) for every aspect and scale tested | [M1:render] |
| Compositor `render()` on Metal, Rgba8 / I420 | 1080p 6.3–9.7 ms; 2160p 17.4–18.7 ms; CPU reference 27–161 ms | [M1:render], noisy machine |

### 2.7 Build and CI

| Measure | Result | Source |
|---|---|---|
| Clean workspace dev build incl. Skia FreeType | 4 min 17 s [M1:scaffold]; 233 s under load average 30–50 [M1:ci-green] | – |
| Same with deps at opt-level 0 | 132 s (ADR-031: keep opt-level 3) | [M1:ci-green] |
| Incremental, real edits | app main.rs 1.6 s; geometry lib.rs (all 15 crates) 3.5 s | [M1:ci-green] |
| Workspace tests (`ci-local-fast`) | 303 passed, 0 failed, 23 ignored/live at the integration merge; UI 32 of 32 | integration merge report |
| CI durations, run 44695891492 | ui 22 s, licenses 1 m 41 s, fast ubuntu 4 m 13 s, fast macOS 6 m 26 s, full ubuntu 27 m 41 s, full macOS 23 m 49 s | [M1:ci-green] |
| First green macOS run | 44705677113: fast 7 m 26 s, full 23 m 12 s | [M1:ci-green] 2nd attempt |
| Latest run | ui 16 s, licenses 1 m 44 s, fast ubuntu 4 m 18 s, fast macOS 8 m 10 s, full ubuntu 19 m 06 s, full macOS 23 m 04 s (all pass); fast windows 5 m 24 s and full windows 10 m 34 s (fail) | GitHub run 44710191597 (m1 @ 76426a6) |

---

## 3. Open risks

1. **No M1 8 GB data.** Every number is from the M3 Pro, including the soak (one debug-build run),
   export speeds (synthetic content) and the probe.
2. **Windows CI is green but young** (run 44719974664). The Windows Skia FreeType build failed in
   earlier runs with STL1000 (clang-cl vs the VS 18 STL) and passed here; it may be cache-dependent.
3. **Kill loss is up to about 1.08 s per track** with 1 s fragments, over the documented ≤ 1 s
   (ADR-008, owner question).
4. **The open tray menu can leak 0–1 frame** into a display recording (ADR-010, owner question).
5. **Mic and camera A/V sync are unmeasured.** System audio is within target. The mic never heard
   a beep (muted output) and the camera saw a dark room.
6. **System audio's time base moved by about 19 ms between sessions** (stable within a session).
   Within the one-frame target, but unexplained; worth a look at the SCK audio PTS mapping.
7. **"Only the captured app" audio** cannot isolate unbundled processes (SCK groups by bundle ID),
   and the wp-mac-sck and e2e results on two unbundled tone apps disagree. Bundled apps isolate.
8. **One display only.** Non-main displays, displays of a different scale, regions on them and
   overlay repositioning across displays were never run live.
9. **Picker path and whole-app exclusion** are untested by design (they need the owner and the
   never-granted release bundle, Q8): MANUAL_TEST P1–P7, B0–B6.
10. **Not run live by agents:** real device unplug (camera, mic, display), real sleep, disk full,
    logout, Mic Mode panel (`SC_LIVE_MIC_MODES=1`). All are owner steps in MANUAL_TEST.
11. **Cut gap up to about 42 ms** at a switch (6 of 15 switches over 34 ms in wp-mac-sck's test);
    cutting at the best point inside the overlap would give 0–21 ms.
12. **Dev environment:** binaries under `~/Documents` hung in dyld `open()` as hosted or disclaimed
    children while a Documents-folder consent was pending; live scripts now stage in `$TMPDIR`, but
    `just test-live` and `just app-driver` still start from the repo. Builds into the shared
    `target/skia` from different worktrees can link another worktree's crates.
13. **60 fps** delivered 51–52 fps at 3024×1964 on a changing test screen (probe allows it).
15. **Timing-sensitive synthetic tests.** `session_synthetic` passed 9 of 10 runs locally; the
    failing run (2 tests, different ones each time) happened while the machine was busy. Watch CI;
    widen the waits if they flake there.

**Fixed at close-out (orchestrator, 2026-11-20, commit after 1b17b1b):**
- The acceptance check found that at 60 fps the last segment could end up to one frame after the
  recording's stop (e2e step 9 failed 2 of 4 runs): a frame stamped just after the stop time could
  reach the router first. The stop now moves to the last segment's end. Step 9: 3 of 3 live runs
  pass.
- Windows: a project `.lock` held by a dead process is now detected (`OpenProcess` /
  `GetExitCodeProcess`), which was why `kill_synth` returned `Locked` on Windows CI.
14. **Carried from M0, unchanged:** gifski notice texts and the gifsicle-feature provenance; BtbN
    for Windows/Linux and the Windows 10 minimum (M6); FFmpeg GPG signature unverified; the helper's
    missing PNG and AV1 decoders; gifski x86_64 not built; Small and High quality tiers untested;
    Linux WebKitGTK and Windows WebView2 preview cost (M6). Since closed: the gifski notice texts
    and the gifsicle-feature provenance (2026-12-25, docs/LICENSES.md §3.2), BtbN (we build our own,
    ADR-048), gifski x86_64 (built in CI) and the FFmpeg signature (ADR-013 update).

Resolved in M1 (were M0 risks): SCK frame copy (not needed), own-UI exclusion across switches,
region/application/app-audio/hot-plug/onboarding/Mic Mode untested (built and tested; see the
caveats above), objc2-app-kit linking CloudKit and CoreData (trimmed), Skia FreeType on Linux
(passes), pause (moved to M7 by plan).

---

## 4. Owner questions and actions

**Questions (answer at the ★ review):**

| # | Question | Options | Where |
|---|---|---|---|
| Q-a | Kill loss bound | **Answered 2026-11-24:** about 1.08 s with 1 s fragments is accepted, nothing longer; the live kill test fails above 1.1 s and a test keeps fragments at 1 s | ADR-008 |
| Q-b | Tray menu leak (0–1 frame) | **Fixed 2026-11-24:** while recording, the tray opens our own menu window, excluded before the recording starts (0 of 37 frames in flow 05) | ADR-010 |
| Q-c | Mic level meter and debug overlay (SPEC v1, on no milestone line) | proposed: M7 (polish and performance pass) | M1_PLAN §1 |
| Q-d | App audio for unbundled apps | proposed: keep App mode, note in the UI that it isolates apps with a bundle ID | ADR-010 |
| Q-e (optional) | Drop Skia's default `pdf` feature (and with it expat) | `default-features = false, features = ["textlayout", "embed-freetype", "jpeg"]`; rebuilds Skia once | LICENSES §2.4 |
| Q8 | Release-bundle test (never-granted bundle, picker, whole-app exclusion, camera/mic prompts) | owner only | MANUAL_TEST §10 |

**Actions:**

| # | Action | Why / when |
|---|---|---|
| 1 | Work through docs/MANUAL_TEST.md (about 53 steps; the ★ list below orders them). | ★ review |
| 2 | Unmute the speakers, light the room, put something in front of the camera, and run `SC_SYNC_RUNS=3 just sync-test`; then the clap step C1. | Gives the missing mic and camera sync numbers (§1 item 5) |
| 3 | Probably nothing to do: agents saw hosted processes hang on `~/Documents` paths from about 22:23 on 2026-11-19, but at close-out (2026-11-20) the dev host read the repo without hanging. If a "would like to access files in your Documents folder" dialog for Simple Capture Dev or `sc-devtools` is still open, answer it. | Only if one is open |
| 4 | Optional: `SC_LIVE_MIC_MODES=1 just test-live simple-capture-capture-macos av_ av_show_mic_modes` (opens Control Center's Mic Mode panel). | Agents skip it to keep your focus |
| 5 | Connect a second display at a different scale for MANUAL_TEST S7 and W4. | Only live gap in sources |
| 6 | **Do not** rebuild or re-sign `~/Applications/Simple Capture Dev.app` (`install.sh --force`). It holds the Screen Recording, Camera and Microphone grants. | Always |
| 7 | Run the benches and a soak on a **base M1 8 GB** if you can get one. | Before M2 (encoder headroom) and M3 (preview, memory) |
| 8 | Arrange a **physical Linux machine** (Intel/AMD iGPU, Wayland and X11) for the WebKitGTK preview bench. | Before M3 preview work, so a fallback decision does not land in M6 |
| 9 | Choose the Windows minimum (10 22H2 vs 10 2004) once our own Windows FFmpeg build exists (you already chose our own builds with networking off, ADR-013). | Before M6 |
| 10 | Review the Small and High quality tiers on a real screen recording (ADR-016). | Before M5 |

---

## 5. Carried to M7

**From pause (M1_PLAN §1 "Not in M1"; ADR-012).** `Session::pause/resume` exist and return
`Unsupported`; the schema's `pauses`, `RecClock` pause maths and the journal `pause`/`resume` events
exist and recovery already folds them, so M7 needs no migration. M7 test items:
- re-stamp the newest frame dropped during a pause at resume (Cap had a bug here);
- rewrite `project.json` at pause and at resume;
- A/V sync across pauses (SPEC Pitfall 2): the sync test with pauses, at start, after each pause and
  at the end;
- switching while paused (the new segment starts at resume);
- resume across sleep (M1 stops and finalizes on sleep);
- the 3-2-1 countdown, start/stop and pause hotkeys, and the floating bar's Restart button.

**Also M7 (SPEC M7 line or proposed):** recovery UI beyond the launch notice, Library, segment
rollover on window resize (`source_resized` is only logged), disk-guard and hot-plug polish,
`cursor.jsonl` and our own click drawing (Q5), the mic level meter and the debug overlay (Q-c).

---

## 6. M0 record (2026-11-19)

M0 was approved by the owner on 2026-11-19. Pre-work before M1, each re-checked by an independent
verifier: native preview on Windows/Linux was not proven, so **webview frames on every OS**
(ADR-007); all three OSes have a system picker, so "System picker…" is a source everywhere
(ADR-028); make-before-break switching on macOS gave 0–28 ms gaps with no wrong frames, and system
audio moved to its own stream with silence filling (ADR-034, ADR-035); 3 of 13 fonts were replaced
(ADR-020); the output became a canvas with a letterbox background (ADR-033). Owner decisions are
recorded in DECISIONS.md (ADR-036 for the M1 plan answers).

| Spike | Verdict | Key verified result | Main corrections / caveats |
|---|---|---|---|
| 1 Helpers | **Pass** | Static FFmpeg 9.0.2 (GPL-2.0+, no network) and gifski 1.34.0. All 29 outputs pass ffprobe, 3 runs out of 3. 1080p30: x264 medium 197 fps, x265 120, SVT-AV1 p8 189, VP9 64, VideoToolbox H.264 191 / HEVC 177. gifski 41 fps at 960×540. Cancel is clean with no leftover processes. | The 4-thread proxy is noisy. FFmpeg palette GIF runs at about realtime. A SIGTERMed gifski partial is truncated. VideoToolbox H.264 (`-allow_sw 0`) fails when either dimension exceeds 4096. |
| 2 Preview | **Pass, keep Tauri** | Every transport: 58.5–60.1 of 60 fps, including full 1080 through the webview. | The constrained pass did not constrain anything. Photon latency, WebKitGTK and WebView2 are untested. |
| 3 macOS pipeline | **Pass** | SCK, camera, mic and system audio each write a fragmented HEVC/AAC .mov; a SIGKILL lost ≤ 0.86 s (M1: up to 1.08 s); all clocks on host time; zero-copy decode into wgpu. | 60 fps at full native size reached only 44.5 fps. Whole-app UI exclusion fails under the dev host. |
| 4 Skia text | **Pass** | Every text style plus colour emoji works; GPU vs CPU max 1/255. | Needs a FreeType source build (stock macOS skia-safe uses CoreText). |

Spike reports: `spikes/0N-*/REPORT.md`; raw evidence as listed in DECISIONS.md "Source keys". No spike
app has its own name or bundle ID any more; everything that needs a permission runs under
`Simple Capture Dev` (ADR-002, CLAUDE.md).

| Item | Where |
|---|---|
| Spec (source of truth) | [docs/SPEC.md](SPEC.md) |
| Architecture | [docs/ARCHITECTURE.md](ARCHITECTURE.md) |
| Decisions (38 ADRs) | [docs/DECISIONS.md](DECISIONS.md) |
| M1 plan and package briefs | [docs/M1_PLAN.md](M1_PLAN.md) |
| Owner test checklist | [docs/MANUAL_TEST.md](MANUAL_TEST.md) |
| Codec matrix, licences, third-party | [CODEC_MATRIX](CODEC_MATRIX.md), [LICENSES](LICENSES.md), [THIRD_PARTY](THIRD_PARTY.md) |
| Research notes | `docs/research/` |
| Helper build tooling (pinned, hash-verified) | [third_party/README.md](../third_party/README.md) |
| Permission dev host (one app, never renamed) | `tools/macos-dev-host/`, rules in [CLAUDE.md](../CLAUDE.md) |

---

## 7. ★ review list (M1)

Allow about 2–3 hours for everything; items 1–5 take about 30 minutes and need no recording.

1. **Read** §1 and §2 above, then the M1 updates in [DECISIONS.md](DECISIONS.md): ADR-037 (the
   plan's own choices and their results) and ADR-038 (choices made inside packages), plus the
   "M1 result/update" blocks in ADR-008, 009, 010, 011, 018, 022, 024, 028, 031, 034 and 035.
2. **Answer** questions Q-a to Q-e in §4 (fragment interval, tray menu, mic meter/debug overlay
   milestone, App audio wording, optional Skia features).
3. **CI:** GitHub run 44719974664 on `m1`: all eight jobs green (macOS, Ubuntu, Windows).
4. **Code tour:** `git diff main...m1 --stat`; ARCHITECTURE §4 (switching as built), §6 (journal
   table), §11 (probe-size rule), §12 (recovery and kill tests).
5. **Licences:** LICENSES §2 (MPL exceptions, Skia vendored set) and §10.
6. **Run the app:** `just run`, then MANUAL_TEST §1 (L1–L4: tray, panel, onboarding) and §2 sources
   S1–S6, S8–S13. Note any prompt in the MANUAL_TEST §12 prompt log.
7. **Switching:** MANUAL_TEST W1–W6 (bar, tray, ⌥⇧S, region, closed window, discard).
8. **System picker:** MANUAL_TEST P1–P7, including P7 (picked display with the bar visible: check
   for our pixels).
9. **Export:** MANUAL_TEST E1–E4; open the 20 aspect × background exports (E2) in QuickTime and
   check the letterbox and colours; E4: is the tray menu or our UI visible anywhere?
10. **Sync:** §4 action 2 (`SC_SYNC_RUNS=3 just sync-test` with sound on and a lit room), then C1
    (clap).
11. **Crash safety and system events:** K1–K2 (kill and relaunch), H1–H8 (hot-plug, unplug,
    display unplug, sleep, quit, low disk, frames-dropping hint).
12. **Second display** (if available): S7 and W4.
13. **Release bundle (Q8, owner only):** MANUAL_TEST B0–B6: never-granted bundle through the
    picker, behaviour after a rebuild, whole-app exclusion (`SC_EXCLUSION=app`), camera and mic
    prompts with our usage strings.
14. **Optional:** `just soak 30` (O1) for an owner soak in the same summary format;
    §4 action 4 (Mic Mode).
15. **Decide:** approve M1 and merge `m1` into `main`, or list fixes.
