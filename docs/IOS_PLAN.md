# simple-capture for iPhone and iPad: build plan

Plan version 1, written 2026-12-01. Once approved this document is frozen: build sessions do not
edit it. Progress goes in each repo's `docs/STATUS.md`; anything that departs from the plan gets an
ADR in that repo's `docs/DECISIONS.md` naming the plan section it replaces.

## How to use this document

- **Owner:** read sections 1 to 3, do Part A once, then start sessions with the prompts in Part B.
  After that your only jobs are the ★ gates (hands-on checks on a real device) and the owner-only
  steps listed in Part A.3.
- **Build sessions:** read Part C (rules) and Part D (architecture) in full before the first task,
  every session. Then work Part E if you are in the `simple-capture` repo, or Part F if you are in
  the `simple-capture-ios` repo. Part G holds the specs both sides implement. Part I lists the
  traps that have already been found; read it before writing code in a new area.

## 1. Context

simple-capture is a Mac-first screen recorder with a light editor (Rust workspace + Tauri v2, repo
`thtmnisamnstr/simple-capture`, local `/Users/gavin/Documents/Development/simple-capture`). The Mac
app is in good shape. The owner wants a sibling app for iPhone and iPad that gives the same
record → edit → export loop with phone-native sources, shares the Mac app's project format, and lets
the Mac pull phone projects and export them in every desktop format.

The build will be done by less capable models in fresh Claude Code sessions, so this plan is written
to be followed literally: fixed decisions, small ordered tasks, exact commands, acceptance checks an
agent can run, prescribed fallbacks, and explicit stop points for the owner.

Why iPhone and iPad are a good second platform when Linux and Windows are not: they use the same
Apple media stack as the Mac (AVFoundation, VideoToolbox, Metal, CoreVideo). The engine crates that
do the editing, compositing, text and playback already run on those frameworks; only the capture
layer and the app shell are new.

## 2. Decisions already made by the owner (do not reopen)

| # | Decision |
|---|---|
| 1 | One universal app for iPhone and iPad, minimum iOS/iPadOS 26.0. |
| 2 | New repo `thtmnisamnstr/simple-capture-ios`, public, MIT, cloned next to the desktop repo. |
| 3 | Same App Store listing as the Mac app, so the same bundle ID: `com.simplecapture.desktop`. |
| 4 | Recording sources in version 1: back camera and front camera at once as separate tracks, plus the microphone; a clip imported from Photos (this is how screen recordings arrive: iOS's built-in screen recorder saves to Photos); "add yourself afterward" (record front camera + mic over an existing clip). |
| 5 | No in-app screen recorder in version 1. The broadcast-extension route has a hard memory cap of about 50 MB and reports of it being killed. It may be added later, only after a soak test on a real device passes. |
| 6 | Editor: the same feature set as the Mac editor, touch-first. |
| 7 | Export on the device: MP4 and MOV (H.264, HEVC) and GIF, saved to Photos or Files. No direct sharing to TikTok, Instagram or YouTube. |
| 8 | The Mac app can pull projects from the phone on demand and export them in every desktop format. Default transport: a local device-to-device link (Wi-Fi, and USB cable where it works). iCloud is an optional extra, off by default. |
| 9 | The privacy promise changes from "no networking code" to "never connects to the internet" (iCloud, only if the user turns it on, is the one exception and is described honestly). |
| 10 | Auto-captions are an optional editor feature on Mac, iPad and iPhone. Windows and Linux captions come later and are not in this plan. |
| 11 | iPad has the same features as iPhone with its own layout, including a larger timeline. No USB cameras. |
| 12 | The Mac app must not regress. Desktop changes are small, isolated, and proven by the existing CI and scripts. |

Plan-level assumptions (mine, not yours; each is cheap to change now and expensive later, so say
so if you disagree):

- iPad keyboard shortcuts and pointer hover count as iPad layout differences (my reading of "any
  other UI/UX changes").
- Windows and Linux get phone projects by copying the `.sc` folder into the Library folder by hand.
- The iPhone/iPad shell is native SwiftUI, not Tauri (Tauri on iOS pulls in HTTP client crates the
  project bans, and the bar is a native feel).
- Captions on the Mac need macOS 26 or later (Apple's new on-device recognizer). On macOS 14 and
  15 the panel says so. The older recognizer was rejected because it needs an extra permission
  and can send audio to Apple's servers.
- Imported clips are always re-encoded once on the phone (a short wait, a small quality cost) so
  HDR, rotated, variable-frame-rate and H.264 clips all behave the same in the editor and on the
  Mac.
- Phone projects are visible in the Files app, so a project can be moved by hand, and iOS device
  backups include them like any other app documents.
- Optional iCloud on the Mac ships in the Mac App Store edition first; the DMG has no
  provisioning profile, which iCloud requires.
- The phone app's version numbers start at 0.1.0 like the Mac app.
- The homebrew tap needs no change: it only ships the Mac DMG.

## 3. What this session does once you approve the plan

1. Saves this plan as `docs/IOS_PLAN.md` in the desktop repo, commits it on `main`
   (`Docs: build plan for the iPhone and iPad app`) and pushes, so both repos can hold an identical
   frozen copy.
2. Updates the project memory with the four decisions from the questions (iOS 26, public MIT repo,
   same listing, Apple-first captions).
3. Nothing else. If you would rather this session did the desktop engine prep (task group D0,
   Part E) itself because it already has the context, say "do D0 here" after approving.

---

## Part A. Owner steps

### A.1 Before the first build session (about 20 minutes plus one large download)

1. **Create and clone the repo.** `--license mit` makes the first commit, so the clone has a `main`
   branch.

   ```bash
   cd /Users/gavin/Documents/Development
   ```

   ```bash
   gh repo create thtmnisamnstr/simple-capture-ios --public --license mit --description "simple-capture for iPhone and iPad" --clone
   ```

2. **Put the plan in it** (after this session has saved `docs/IOS_PLAN.md`).

   ```bash
   mkdir -p simple-capture-ios/docs && cp simple-capture/docs/IOS_PLAN.md simple-capture-ios/docs/PLAN.md
   ```

3. **Point the command line at the full Xcode.** Today `xcode-select -p` prints
   `/Library/Developer/CommandLineTools`; iOS builds, the simulator and the Claude app's simulator
   panel need `/Applications/Xcode.app` (Xcode 27.2 is already installed).

   ```bash
   sudo xcode-select -s /Applications/Xcode.app/Contents/Developer
   ```

   What this changes for the Mac app: local builds of `simple-capture` will compile against
   Xcode 27.2's SDK instead of the Command Line Tools' 26.6 SDK, so the first build afterwards
   recompiles Skia and the other native code (slow, once). CI is unaffected. Task D0.1 proves the
   Mac app still builds and passes its checks; if it does not, undo with
   `sudo xcode-select -s /Library/Developer/CommandLineTools` and the iOS repo still works, because
   its `just` recipes set `DEVELOPER_DIR` themselves (you only lose the simulator panel).

4. **Download the iOS simulator runtime** (several GB).

   ```bash
   xcodebuild -downloadPlatform iOS
   ```

   Check: `xcrun simctl list runtimes` lists an iOS runtime.

5. **Install XcodeGen** (generates the Xcode project from a text file, so no agent ever edits a
   `.pbxproj`).

   ```bash
   brew install xcodegen
   ```

6. **Sign Xcode in to your Apple developer account:** Xcode → Settings → Accounts → add the Apple
   account that owns the simple-capture team. Agents never touch signing; this lets Xcode create an
   Apple Development certificate the first time you run on a device.

### A.2 Before the first ★ gate (end of M0)

7. **Get a device ready.** An iPhone on iOS 26 or later: connect it by cable, tap Trust, turn on
   Settings → Privacy & Security → Developer Mode (the phone restarts), then open Xcode → Window →
   Devices and Simulators and wait until it shows as ready. Do the same for an iPad before M7.
   Nothing in the plan needs a device before the M0 gate; every agent check runs on the Mac or in
   the simulator.

### A.3 Owner-only steps later in the plan

| When | What only you can do |
|---|---|
| D1 gate | Five-minute smoke test of the Mac app after the engine changes. |
| D2 gate | Read and approve the new wording of the SPEC's privacy rule. |
| D3 | Run the spike build once, answer the Local Network prompt, switch the permission off and on by hand. Approve the speech-model download if macOS asks for one. |
| M0 gate | Connect the iPhone, run `just device`, run the Lab tests. If Xcode will not sign `com.simplecapture.desktop` for iOS, decide how to proceed (M0.13). |
| M1 to M8 gates | Hands-on checks on the phone (and the iPad from M8), 10 to 20 minutes each. |
| D6 / M9 gate | Pair the phone with the Mac, run the device-link script, including once over a cable. |
| D7 / M10 gates | Try captions on the Mac and on the phone. If macOS or iOS turns out to need a speech permission, approve the usage string; on the Mac that may mean reinstalling the dev host yourself (`tools/macos-dev-host/install.sh --force` resets its grants). |
| Before M11 | **Change the shared App Store subtitle.** Name and subtitle are shared by the Mac and iPhone listings; "Screen Recorder & Editor" is not true of the phone app. Pick wording that fits both. |
| M11 | In App Store Connect: Add Platform → iOS on the existing record; enter the iOS description, keywords, screenshots and age rating; keep the privacy label "Data Not Collected"; answer export compliance (standard OS encryption only). Upload the build (`xcrun altool --upload-app -t ios` with your existing API key, or Xcode's Organizer), test through TestFlight, submit. |
| D9 / M12 (optional) | Create the container `iCloud.com.simplecapture.desktop` and enable iCloud on the App ID. This invalidates the Mac App Store provisioning profile: regenerate it with `scripts/appstore-setup.sh` and update the CI secret before the next store build. Sign the test devices in to iCloud. |

---

## Part B. Kickoff prompts

Run one build session per repo at a time. The desktop group D0 must be merged before the iOS
session can finish M0, so start with the desktop prompt.

**Desktop repo, first and every later session** (open Claude Code in
`/Users/gavin/Documents/Development/simple-capture`):

```text
Read docs/IOS_PLAN.md from top to bottom before doing anything else. You are working the desktop
workstream (Part E) in this repo. Follow Part C (rules) exactly. Find the first Part E task that is
not ticked under "iPhone and iPad companion" in docs/STATUS.md and start there. Do one task at a
time: make the change, run every acceptance check, show me the real output, tick the task in
docs/STATUS.md, commit. Stop at the next ★ owner gate, or as soon as a task says to stop. Never
start a Part F task: that work belongs to the simple-capture-ios repo.
```

**iOS repo, first and every later session** (open Claude Code in
`/Users/gavin/Documents/Development/simple-capture-ios`):

```text
Read docs/PLAN.md from top to bottom before doing anything else. You are working the iPhone and
iPad workstream (Part F) in this repo. Follow Part C (rules) exactly. If docs/STATUS.md does not
exist yet, start at task M0.1. Otherwise start at the task it names as next. Do one task at a time:
make the change, run every acceptance check, show me the real output, update docs/STATUS.md,
commit and push. Stop at the next ★ owner gate, or as soon as a task says to stop. Never edit
anything under engine/: that is the desktop repo, and its changes are Part E work done there.
```

**After a ★ gate** (either repo), paste what you found, then:

```text
Gate <name> result: <passed | failed: what I saw>. Record it in docs/STATUS.md. If it passed,
continue with the next task. If it failed, fix only what I described, rerun that task's checks, and
stop for me to try again.
```

---

## Part C. Rules for every build session

These rules are copied into `CLAUDE.md` of the iOS repo by task M0.1 and added to the desktop
repo's `CLAUDE.md` by task D0.1, so they bind every later session automatically.

### C.1 The working loop

1. Read Part C and Part D. Read the Part I traps for the area you are about to touch.
2. Open `docs/STATUS.md` and find the next task. Read the whole task before changing anything.
3. Make the smallest change that completes the task. Do not tidy, rename or "improve" nearby code.
4. Run every acceptance check exactly as written. Put the real output in your report. A check you
   did not run counts as failed; never write "should pass".
5. Tick the task in `docs/STATUS.md` with one line saying what was verified and how.
6. Commit with a plain-English subject in the form `Area: what changed`. iOS repo: push to `main`.
   Desktop repo: follow C.4.
7. Go to the next task, or stop if the next item is a ★ owner gate.

### C.2 When something goes wrong

- **A check fails:** fix the cause. Never weaken the check: do not delete, skip or `#[ignore]` a
  test, lower a threshold, or change an expected value to match wrong output.
- **It fails twice:** use the task's "If it fails" fallback. If the task has none, write a
  "Blocked" entry in `docs/STATUS.md` (what you tried, the exact error text, your best guess at the
  cause) and end the session. Do not invent a different architecture.
- **The plan names a file, function or line that is not there:** line numbers in this plan come
  from desktop commit `2ef208e` and are hints. Search for the symbol (`grep -rn "fn name" engine/`
  or in the desktop repo), use the real location, and note it in `docs/STATUS.md`. If the thing is
  truly gone, stop and write "Blocked".
- **The plan is silent:** choose the option closest to how the desktop app already does it, and
  record it as an ADR in `docs/DECISIONS.md` (same format as the desktop repo: `## ADR-NNN: Title`
  then bold-label bullets Status, Context, Evidence, Decision, Alternatives, Consequences) before
  writing the code that depends on it.
- **A decision in section 2 looks wrong:** do not change it. Write the evidence in
  `docs/STATUS.md` under "Questions for the owner" and carry on with other tasks.

### C.3 Never (both repos)

- Never add a dependency the plan does not name (Cargo crate, Swift package, brew formula, npm
  package, GitHub Action) without the owner's yes. Allowed additions are listed in D.9.
- Never add code that talks to the internet: no URLSession, no HTTP client crates, no analytics,
  crash reporting, remote config, update checks, or web views loading remote pages. The only
  network code is the device link (local network only) and, in its own milestone, iCloud.
- Never create or change certificates, App IDs, bundle identifiers, provisioning profiles,
  entitlements, capabilities or App Store Connect records, and never upload a build, unless the
  task says so and marks it as agent-safe. Signing and store steps belong to the owner.
- Never commit recordings, camera footage, screenshots of the owner's screen, signing files, keys,
  tokens, or `.sc` projects other than the small synthetic fixtures the plan names. Both repos are
  public.
- Never bring a window to the front or take keyboard focus. The owner keeps working while you run
  things. Do not open Simulator.app, Xcode's window, System Settings or a browser.
- Never approve, pre-approve or reset a privacy permission (no `tccutil`, no TCC database edits,
  no `simctl privacy` on anything except the simulator device this repo creates).
- Never mark a ★ gate as passed. Only the owner does that.

### C.4 Desktop repo (`simple-capture`) extra rules

- Everything already in that repo's `CLAUDE.md` still holds (one dev host app, no focus stealing,
  live-run lock).
- One branch and one pull request per Part E task: branch `companion/<task-id>` (for example
  `companion/d0-2`). Before opening the PR run `just ci-local-fast`. Merge only when GitHub CI is
  green on all three OSes: `gh pr checks <number> --watch --fail-fast`, then
  `gh pr merge <number> --squash --delete-branch`. Never push to `main` directly.
- Apple-only code is behind `cfg` gates so Windows and Linux builds do not change. A Part E task
  that makes a Windows or Linux test fail is not done.
- Do not touch `tools/macos-dev-host/`, `scripts/macos-sign.sh`, `scripts/mas-*.sh`,
  `app/macos/*.plist`, `app/tauri*.conf.json` or `.github/workflows/{package,app-store}.yml`
  unless the task lists that file.
- Never rebuild, re-sign or reinstall `Simple Capture Dev.app`. If a task needs a new Info.plist
  key in the dev host, it is an owner step (Part A.3); stop and ask.

### C.5 iOS repo (`simple-capture-ios`) extra rules

- Never edit anything under `engine/`. It is the desktop repo as a git submodule pinned to a
  commit. Engine changes are Part E tasks done in the desktop repo; afterwards move the pin with
  `just engine-bump <sha>` (D.3).
- Never hand-edit `*.xcodeproj` or `*.pbxproj`; they are generated and git-ignored. Edit
  `app/project.yml` and run `just gen`.
- Run builds and tests through `just` recipes, which set `DEVELOPER_DIR` and the Skia build
  variables. Do not call `cargo`, `xcodebuild` or `xcrun` directly for anything a recipe covers.
- Use the simulator headless (`just sim-*` recipes) or through the Claude app's simulator panel.
  Camera, multi-camera, Photos import of real clips, the device link over USB, and performance
  cannot be proven in the simulator: those are ★ gate items, never agent claims.
- Swift: Swift 6 language mode with complete concurrency checking, SwiftUI first, UIKit only where
  the plan names it. No third-party Swift packages. Format with `just fmt` (Xcode's bundled
  `swift format`).
- Every screen works with Dynamic Type, VoiceOver labels, light and dark appearance, and any window
  size (iPad multitasking, iPhone Duo). Never set `UIRequiresFullScreen`.
- Every task that adds behaviour adds a test for it at the lowest level that can prove it: Rust
  host test, then Swift unit test, then simulator UI test.

### C.6 Shared contracts

The project folder format, the JSON shapes that cross the Rust/Swift boundary, the device-link
protocol and the caption markers are defined once, in desktop-repo code, and specified in Part G.
To change one: desktop PR first (code, tests, ADR), then `just engine-bump` in the iOS repo. Never
define a second copy of a shared type by hand where a generated or tested mirror is prescribed.

### C.7 What "done" means

- A task: every acceptance check passed in this session, STATUS ticked, committed.
- A milestone: all its tasks done, `just check` green locally, CI green, the milestone's section
  of `docs/MANUAL_TEST.md` written, and the ★ gate passed by the owner.

## Part D. Architecture

### D.1 Shape

```
simple-capture (desktop repo)                       simple-capture-ios (new repo)
  crates/*            engine crates   <── git submodule at engine/ ──  rust/sc-mobile   Rust FFI crate (UniFFI)
  apple/SimpleCaptureKit              <── local Swift package ──────   app/             SwiftUI shell
     SCLinkProtocol, SCLink, SCSpeech   (libraries, both apps)
     sc-companion                       (Mac-only helper executable)
  app/  Tauri shell ── spawns sc-companion, talks JSON lines over stdio
```

**On the phone, Swift does:** the UI, camera and microphone capture, writing track files
(AVAssetWriter), Photos import, encoding exports (AVAssetWriter, ImageIO), the device-link server,
speech recognition, permissions and app lifecycle.

**On the phone, Rust does (the same code the Mac runs):** the project format, the edit model and
undo, compositing (wgpu on Metal), text (Skia), decoding (AVAssetReader), playback mixing and clock
(cpal), rendering export frames and mixing export audio, thumbnails and waveforms, crash recovery.

**On the Mac:** a small bundled Swift helper, `sc-companion`, does the device link and speech
recognition. The Tauri app starts it only when the user opens "Copy from iPhone or iPad" or
generates captions, and talks to it over stdin/stdout. Rust on the Mac never opens a socket.

Why these choices (each is settled; ADR numbers are assigned when the task writes them):

| Choice | Reason | Rejected |
|---|---|---|
| Separate iOS repo, engine as a submodule pinned to a desktop commit | The Mac repo stays untouched by iOS build machinery; the phone always runs a known engine version. | Adding iOS crates to the desktop workspace; git dependencies (no local iteration). |
| Native SwiftUI shell | Native feel; Tauri on iOS drags in the HTTP crates `deny.toml` bans. | Tauri mobile. |
| Session logic copied into `sc-mobile` from the desktop `app/src` | The editor session code lives in the Tauri shell, not in a crate. Extracting it would be a large change to a Mac app that must not regress. | Extracting a shared session crate now. |
| JSON across the Rust/Swift boundary, same shapes as the desktop's Tauri commands and events | The Rust session code ports nearly verbatim, and Swift types port one-to-one from the existing TypeScript mirrors. | Fully typed UniFFI records for `Doc`/`EditOp` (a second schema that drops unknown fields). |
| Recording written by Swift, `project.json` assembled by Rust | AVCaptureMultiCamSession and AVAssetWriter are simplest in Swift; only Rust knows the project format. | `sc_record::Session` on iOS (built around screen capture); Swift writing `project.json`. |
| No new enum variants in the project format | `ProjectV1::load` fails on an unknown variant, so older Mac versions would hide phone projects. Phone projects use existing `SourceDescriptor` variants and put provenance in `extra`. | A new `imported` source kind. |
| Export pulls frames from Rust into a Swift AVAssetWriter | `sc_export::ExportJob` spawns FFmpeg, which iOS cannot do; `plan`, `FrameRenderer` and the audio mix are process-free and reusable. Pulling gives backpressure and pause for free. | Rust pushing frames through callbacks. |
| Swift on the Mac lives in a helper process | No new Rust dependency, Rust keeps zero networking symbols, a Swift crash cannot kill a recording, and the helper pattern (FFmpeg) already exists in signing and checks. | Linking Swift into the Tauri binary (`swift-rs`); Network.framework through objc2. |
| Phone listens, Mac connects | The Mac already holds the outgoing-network entitlement and needs no new one; the phone is the device with the data. | Mac listening (new entitlement, inbound surface); MultipeerConnectivity (no resume); HTTP. |

### D.2 The iOS repo layout

```
simple-capture-ios/
  CLAUDE.md  README.md  LICENSE  justfile  deny.toml  .gitignore  .gitmodules
  docs/        PLAN.md (frozen)  STATUS.md  DECISIONS.md  MANUAL_TEST.md  PORTED_FROM.md
  engine/      git submodule: thtmnisamnstr/simple-capture at a pinned commit on main
  rust/
    Cargo.toml  Cargo.lock  rust-toolchain.toml  .cargo/config.toml
    sc-mobile/           the FFI crate: crate-type ["staticlib","lib"], lib name sc_mobile
      src/  lib.rs engine.rs events.rs error.rs assemble.rs editor.rs editor_render.rs
            editor_media.rs library.rs exports.rs export_run.rs stage.rs sink.rs dto.rs captions.rs
      tests/             host tests; tests/fixtures/*.json are written by tests, read by Swift
    uniffi-bindgen/      src/main.rs = fn main() { uniffi::uniffi_bindgen_swift() }
  app/
    project.yml          XcodeGen spec (the .xcodeproj is generated and git-ignored)
    Sources/
      App/               entry point, scene lifecycle, launch-argument router, Lab (debug only)
      EngineFFI/         generated UniFFI Swift only (its own module; git-ignored content)
      Engine/            EngineClient actor, event hub, JSON mirrors
      Capture/           RecordingClock, TrackWriter, capture sources, recorder
      Library/ Record/ Editor/ Export/ Import/ Link/ Captions/ Settings/   one folder per feature
    Resources/           Assets.xcassets, PrivacyInfo.xcprivacy (fonts are copied in at build time)
    Tests/               unit tests (simulator)      UITests/   XCUITest flows
  scripts/     doctor.sh build-rust.sh gen-xcode.sh sim.sh engine-bump.sh check-lock.sh netcheck.sh
  build/       git-ignored: ScMobile.xcframework, headers, derived data, screenshots
  .github/workflows/ci.yml
```

Hard layout rule: the only `[workspace]` manifest outside `engine/` is `rust/Cargo.toml`. A
workspace manifest at the repo root would swallow `engine/` and Cargo fails with "multiple
workspace roots".

`rust/Cargo.toml` must declare for itself (none of this is inherited from the engine):
`resolver = "3"`; `[workspace.package]` with `edition = "2024"`, `rust-version = "1.100"`,
`license = "MIT"`, `publish = false`; `[profile.dev.package."*"] opt-level = 3`;
`[profile.release] debug = 1`; `[workspace.lints]` copied from `engine/Cargo.toml`.

`rust/rust-toolchain.toml`: channel `1.100.0` (always the same as `engine/rust-toolchain.toml`),
components `clippy`, `rustfmt`, targets `aarch64-apple-ios`, `aarch64-apple-ios-sim`,
`aarch64-apple-darwin`.

`rust/.cargo/config.toml` `[env]`: `FORCE_SKIA_BUILD = "1"`; `SKIA_GN_ARGS` copied character for
character from `engine/.cargo/config.toml`;
`BINDGEN_EXTRA_CLANG_ARGS_aarch64_apple_ios_sim = "--target=arm64-apple-ios-simulator"`;
`DEVELOPER_DIR = { value = "/Applications/Xcode.app/Contents/Developer", force = false }`.

`sc-mobile` dependencies: explicit paths into the engine
(`simple-capture-core = { path = "../../engine/crates/core" }`, likewise `geometry`, `platform`,
`decode`, `render`, `text`, `record`, `export`, and
`simple-capture-player = { path = "../../engine/crates/player", default-features = false, features = ["output"] }`);
`simple-capture-av-apple` under `[target.'cfg(any(target_os = "macos", target_os = "ios"))'.dependencies]`;
`uniffi` pinned with `=` to the version spike S4 proves (start with `=0.33.0`); `serde`,
`serde_json`, `tracing`, `anyhow` at exactly the versions in `engine/Cargo.toml`.
From `sc_export`, `sc-mobile` may import only `plan`, `settings`, `recipe` and
`audio::mix_samples`. It never names `ExportJob`, `encode`, `probe`, `validate` or `sc_helpers`:
those spawn processes.

### D.3 Build pipeline and `just` recipes

The Rust build is not an Xcode build phase. `just` drives everything; every recipe exports
`DEVELOPER_DIR` (default `/Applications/Xcode.app/Contents/Developer`) and runs cargo from `rust/`
with `--locked`.

| Recipe | What it does |
|---|---|
| `just doctor` | Checks Xcode, an iOS simulator runtime, a simulator device named `sc-iphone` (creates it with `xcrun simctl create` if missing), xcodegen, rustup targets, the `engine` submodule and its pin. Prints the exact fix for anything missing and exits non-zero. |
| `just rust [sim\|all]` | `scripts/build-rust.sh`: builds `libsc_mobile.a` for `aarch64-apple-ios-sim` (and `aarch64-apple-ios` with `all`), runs the workspace's own `uniffi-bindgen` on the built library to generate Swift, header and modulemap, moves the Swift into `app/Sources/EngineFFI/`, and runs `xcodebuild -create-xcframework` into `build/ScMobile.xcframework`. Generated files are never edited or committed. |
| `just gen` | Copies `engine/assets/fonts` into `build/fonts`, then `xcodegen generate --spec app/project.yml`. Fails if the xcframework is missing. |
| `just build` | `rust sim`, `gen`, then `xcodebuild build` for the simulator into `build/dd`. |
| `just test-rust` | `cargo test --locked -p sc-mobile` on the Mac host. Most logic is tested here. |
| `just test-sim` | `xcodebuild test` (unit and UI tests) on the `sc-iphone` simulator, headless. |
| `just sim-run [args…]` | Boots the simulator headless, installs and launches the app with launch arguments. |
| `just sim-shot NAME [args…]` | `sim-run`, waits for the screen to settle, saves `build/shots/NAME.png`. The agent then reads the PNG. |
| `just fmt` / `just lint` | `cargo fmt`, `swift format`; clippy with `-D warnings` on `sc-mobile` only, `swift format lint --strict`. |
| `just netcheck` | Greps Swift and Rust for networking APIs outside `app/Sources/Link/` (and later the iCloud folder). |
| `just check` | `lint`, `cargo deny check`, `netcheck`, `test-rust`, `build`, `test-sim`, and `git -C engine status --porcelain` must be empty. This is the merge bar. |
| `just device` | Builds for the connected device with automatic signing, installs and launches. Run by the owner, or by a session only when the owner asks in that session. |
| `just engine-bump SHA` | See below. |

**Launch-argument router (debug builds only).** So that every screen is reachable without taps:
`-scScreen library|record|editor|export|import|settings|link|lab`, `-scDemo 1` (creates a
synthetic demo project through the engine), `-scAppearance light|dark`, `-scTextSize xxxl`. UI
screenshots in acceptance checks are taken with these.

**Lab (debug builds only).** A screen listing self-tests the owner runs on a real device at ★
gates. Each item runs unattended and ends with a large PASS or FAIL plus the measured numbers, so
no gate needs the Xcode console.

**Engine pin.** `engine` always points at a commit that is on the desktop repo's `main`.
`just engine-bump SHA`:

1. `git -C engine fetch origin` and check `git -C engine merge-base --is-ancestor SHA origin/main`.
2. Save `git -C engine rev-parse HEAD` as OLD, then `git -C engine checkout SHA`.
3. `cp engine/Cargo.lock rust/Cargo.lock`, then `cargo metadata --format-version 1 >/dev/null`
   from `rust/` (the one place cargo runs without `--locked`), then `scripts/check-lock.sh`, which
   fails if any crate present in both lock files has a different version. Never run `cargo update`.
4. Print `git -C engine diff OLD..SHA -- app/src/editor.rs app/src/editor_render.rs
   app/src/editor_media.rs app/src/library.rs app/src/exports.rs app/src/dto.rs ui/src/lib`.
   Port every change shown into `sc-mobile` and the Swift mirrors, and update
   `docs/PORTED_FROM.md` (one row per ported file: engine path, engine SHA it matches).
5. `just check`, then commit `Engine: bump to <short sha>`.

### D.4 The Rust FFI crate, file by file

`sc-mobile` is the desktop session layer with Tauri removed. Copy, then adapt; do not redesign.

| Desktop file (`engine/app/src/`) | In `sc-mobile` |
|---|---|
| `editor.rs` | Copy. Keep `Session`, the action match, `editor_state`, autosave (400 ms debounce), clipboard, silences, retitle. `Core` becomes `Engine`; `emit` becomes `events.on_event`. Delete the actions `rect`, `pick_color`, `choose_folder`, `copy_file`, `open_file`. `export` becomes `start_export`. |
| `editor_render.rs` | Copy. Keep the loop, the `Shown` dedupe, `PLAYHEAD_EVERY`, the `editor-frame` JSON. Native surface only. Add an `active` gate on the existing Condvar that parks the thread. |
| `editor_media.rs` | Copy verbatim (peak and thumbnail file names stay the same, so a pulled project's cache is valid on the Mac); only the emit call changes. |
| `library.rs` | Copy verbatim. Trash becomes `remove_dir_all` after the lock check; Swift confirms with the user first. |
| `exports.rs` | Copy `ExportStore`, options, estimate, presets. Drop folder bookmarks and file actions. Add the format whitelist (G.2). |
| `dto.rs` | Copy only `export_state`, `export_progress`, `recovery`. |
| `stage.rs` | Copy only `fit` and its tests. |
| `sink.rs` | Copy only the native arm (`metal_layer_surface` + `present`). |
| `core.rs` | Do not copy. Hand-port `rename_recording`, `move_folder_to_title`, `on_export_state`. |
| `settings.rs` | Port `default_camera_key` only. App settings live in Swift (`UserDefaults`). |
| `about.rs` | Port the `library*` actions into `Engine::app`. |
| everything else (`protocol`, `sandbox`, `tray`, `appmenu`, `shortcuts`, `objc`, `preview`, `live`, `still`, `meter`, `driver`, `signals`, `state`, `commands`, `main`) | Not ported. |

`assemble.rs`, `export_run.rs`, `engine.rs`, `events.rs`, `error.rs` and `captions.rs` are new and
specified in Part G.

### D.5 The Swift app

- **Targets** (in `app/project.yml`): `SimpleCapture` (the app, iPhone and iPad, deployment target
  26.0, `TARGETED_DEVICE_FAMILY "1,2"`, bundle ID `com.simplecapture.desktop`, automatic signing,
  `DEVELOPMENT_TEAM` read once from `engine/app/macos/entitlements.appstore.plist`);
  `EngineFFI` (a static framework containing only the generated UniFFI Swift, linking
  `build/ScMobile.xcframework`, with `OTHER_LDFLAGS` `-lc++` plus what
  `cargo rustc -p sc-mobile --target aarch64-apple-ios -- --print native-static-libs` prints);
  `SimpleCaptureTests`; `SimpleCaptureUITests`. `EXCLUDED_ARCHS[sdk=iphonesimulator*] = x86_64`.
  Local package: `SimpleCaptureKit` at `../engine/apple/SimpleCaptureKit` (from M9).
- **No entitlements file and no capabilities in version 1.** Camera, microphone, Photos-add and
  local network need only Info.plist strings. Adding any capability to the shared App ID
  invalidates the Mac App Store provisioning profile CI uses; only the iCloud milestone does it,
  as an owner step.
- **Swift settings:** Swift 6 language mode; app target with default MainActor isolation
  (`SWIFT_DEFAULT_ACTOR_ISOLATION = MainActor`); `EngineFFI` without it. If XcodeGen or Xcode
  rejects that setting, record it in an ADR and annotate UI types with `@MainActor` by hand.
- **Talking to Rust:** one `actor EngineClient` owns the `Engine` and the open `EditorSession`.
  Every FFI call goes through it, except `seek`, `resize` and `set_active`, which are safe to call
  from the main thread. Rust events arrive on Rust threads: the callback only decodes the JSON and
  hops to the main actor; it never calls back into the engine.
- **Capture and export code** runs on its own serial `DispatchQueue`s inside `final class` types
  marked `@unchecked Sendable`. Do not put per-frame work in actors.
- **Projects live in the app's `Documents/` folder**, with `UIFileSharingEnabled` and
  `LSSupportsOpeningDocumentsInPlace` on, so `.sc` folders show in the Files app and in Finder's
  device file sharing. That is the manual way to move a project (and the Windows/Linux path).
- **Fonts:** only the families bundled with both apps (`engine/assets/fonts`), so text looks the
  same on the Mac. No system-font picker on the phone.

### D.6 Lifecycle rules (iOS kills apps that get these wrong)

| Event | Required behaviour |
|---|---|
| Scene will resign active | Call `engine.setActive(false)` synchronously; it returns only after the render thread is parked, playback is paused and autosave is flushed. Stop pulling export frames. A recording keeps going (Control Center and notifications also cause this). |
| Scene entered background | Recording: stop and finalize the take now. Export: already paused. Link server: send `bye{background}` and stop listening. |
| Scene became active | `setActive(true)`, `audioReset()`, re-attach the Metal layer size, restart the link listener if it was on. An export whose writer failed while away deletes its partial file, calls `restart()` and starts again from frame 0. |
| Audio interruption ended, audio route changed | `audioReset()`. Only Swift touches `AVAudioSession`. |
| Capture session interrupted (phone call, another app's camera) | Finalize the take up to that point; show "Recording stopped: the camera was needed elsewhere." |
| Memory warning | `engine.memoryWarning()`; drop Swift image caches. |
| Thermal state `.serious` | Recording shows a warning; `.critical` stops and finalizes. Export keeps going. |
| Free space under 500 MB | Recording stops and finalizes with a message; export and import refuse to start and say how much is needed. |
| Launch | `Engine.new` removes stale `.lock` files, then runs the recovery scan; recovered projects are badged in the Library. |

### D.7 Recording, import and export in one paragraph each

**Recording.** A `CaptureSource` protocol has two implementations: `CameraCaptureSource`
(AVCaptureMultiCamSession with back camera, front camera and microphone; one camera when multi-cam
is unsupported or the user picks one) and `SyntheticCaptureSource` (generated frames whose colour
encodes the frame index, and a click track; used in the simulator and in tests). One
`RecordingClock` turns host timestamps into recording time (G.3). One `TrackWriter` per track
writes fragmented QuickTime `.mov` (HEVC 8-bit, AAC, one-second fragments) with the same settings
as `engine/crates/av-apple/src/writer.rs`. Rust `recording_begin` creates the project folder and
`project.json` before the first frame; `recording_finish` probes the files and finalizes it.

**Import.** The user picks a clip with the system photo picker (no Photos permission needed). The
clip is always re-encoded through the same `TrackWriter`s (upright, 8-bit SDR Rec.709, constant
project conventions), video to `tracks/screen-000.mov` and all its audio mixed to
`tracks/device_audio.mov`, then assembled exactly like a recording. Re-encoding is what makes HDR,
rotated, variable-frame-rate and H.264 clips all behave.

**Add yourself afterward.** With the editor closed, the main track plays in an `AVPlayer` started
at a known host time while the front camera and microphone record through the normal recorder;
`add_tracks` appends the new tracks. Without headphones the clip plays muted (the microphone
would record it); with headphones it plays aloud.

**Export.** Rust plans the export and renders frames; Swift's `requestMediaDataWhenReady` loop
pulls NV12 frames and float audio from `ExportRun` and feeds an AVAssetWriter (H.264 or HEVC, AAC).
GIF pulls RGBA frames into an ImageIO `CGImageDestination`. The result is saved to Photos
(add-only permission) or to Files (a document picker). Export runs only while the app is in the
foreground; the screen stays awake and the UI says to keep the app open.

### D.8 Screens

Use standard SwiftUI components, system materials, SF Symbols and sheets with detents. Layout
switches on horizontal size class, never on device type, so iPhone Duo and iPad multitasking get
the right layout automatically.

| Screen | Compact width (iPhone) | Regular width (iPad, wide windows) |
|---|---|---|
| **Library** (root) | `NavigationStack`. Two-column grid of posters with title, length and date; badges "Recovered" and "On your Mac". Bottom bar: large Record button, Import button. Toolbar: Settings. Long-press menu: Edit, Export, Rename, Add Yourself, Delete. Empty state explains Record and Import. | Same content, adaptive grid with more columns. |
| **Record** | Full-screen cover. Main camera preview fills the screen, the other camera is a bubble. Controls: record/stop, pause/resume, mode (Both, Back, Front), microphone toggle with a level meter, elapsed time. Orientation is locked from the moment recording starts. | Same. |
| **Editor** | Top bar: back, title (tap to rename), Undo, Redo, Export. Preview. Transport row (play/pause, time). Timeline. Bottom tool strip that changes with the selection (Split, Delete, Duplicate, Speed, Mute, Text, Blur, Camera, Frame, Audio, Silences, Captions). Tools open as sheets with a small detent so the preview stays visible. | Preview top-left, inspector in a fixed right column (the same tool panels, not sheets), a taller timeline across the bottom showing every lane at once (text, blur, video, camera, audio waveforms). Hardware-keyboard shortcuts and pointer hover. |
| **Export** | Sheet: format, codec, size, quality, estimate, destination (Photos or Files), then progress with Cancel. | Popover or sheet, same content. |
| **Import** | Sheet with two choices, "Screen recording" and "Video", each opening the photo picker with that filter; then progress while the clip is prepared. | Same. |
| **Settings** | Recording defaults, Copy to Mac (pair, paired Macs, forget), Captions (language, download), Storage (space used per project), About (version, licenses, privacy policy). | Same, as a form sheet. |

Rules for every screen: every control has an accessibility label; text scales with Dynamic Type up
to the largest accessibility size without clipping; hit targets are at least 44 by 44 points;
light and dark both look right; nothing depends on colour alone.

The timeline is one custom `UIView` (wrapped in `UIViewRepresentable`) that draws only the visible
time range and handles pan, pinch-zoom, tap, long-press and drag itself. Port the pixel/time maths
and snapping from `engine/ui/src/lib/editor.ts`; do not use a `UIScrollView` with a giant content
size, and do not build the timeline from one SwiftUI view per clip.

The iPad keyboard shortcuts mirror the desktop editor's (read the key handler in
`engine/ui/src/routes/Editor.svelte` and list the result in `docs/MANUAL_TEST.md`): at least Space,
J/K/L, arrow keys, Delete, ⌘Z, ⇧⌘Z, ⌘C, ⌘X, ⌘V, ⌘D, ⌘E, T, and the split key.

### D.9 Dependencies the plan allows

- iOS repo, Cargo: `uniffi` (and what it pulls in). Everything else comes through the engine.
- iOS repo, Swift: `SimpleCaptureKit` from `engine/`. No remote Swift packages.
- iOS repo, tools: `xcodegen`, `just`, `cargo-deny`, `cargo-about` (all already used by or
  installed for the desktop repo except `xcodegen`); `swift format` from Xcode.
- Desktop repo: no new Cargo crates and no new npm packages. `apple/SimpleCaptureKit` uses only
  Apple frameworks (Foundation, Network, CryptoKit, CoreImage, Speech, AVFoundation).
- Anything else: ask the owner first.

## Part E. Desktop workstream (repo: simple-capture)

Every task is one branch and one PR (C.4). Every task ends with these **standard checks** unless
it says otherwise: `just ci-local-fast` passes locally, `scripts/ci/netcheck.sh` prints
`netcheck: ok`, and GitHub CI is green on macOS, Windows and Linux before merging. ADRs take the
next free number in `docs/DECISIONS.md` (the last one today is ADR-059); the titles below are fixed.

**Order and what the iOS repo waits for**

| Group | What | iOS repo needs it for |
|---|---|---|
| D0 | Baseline and bookkeeping | |
| D1 ★ | Engine builds for iOS | M0 (engine pin) |
| D2 ★ | Policy wording and ADRs | |
| D3 ★ | Helper spike | |
| D4 | SimpleCaptureKit: protocol, transport, helper | M9 (needs D4.2) |
| D5 | Phone projects on the desktop | D5.3 needs iOS M2 |
| D6 ★ | Device link in the Mac app | gate needs iOS M9 |
| D7 ★ | Captions on the Mac | M10 (needs D7.1 and D7.2) |
| D8 | Release support | M11 |
| D9 ★ | iCloud outbox (optional) | M12 |

D2 to D5 can proceed while the iOS session works M0 to M8.

### D0. Baseline

**D0.1 Baseline and bookkeeping.**
- Run `git status` (must be clean, on `main`) and `just ci-local-fast` before changing anything.
  The first build after the owner's `xcode-select` switch recompiles native code; that is
  expected. If the untouched `main` fails, stop and tell the owner (the fix is to undo the
  switch, Part A.1 step 3).
- Add a section `## iPhone and iPad companion work` to `CLAUDE.md` containing C.1 to C.4, C.6 and
  C.7 of this plan and the line "The plan is docs/IOS_PLAN.md; it is frozen."
- Add a section `## iPhone and iPad companion` to `docs/STATUS.md` with an unticked checklist of
  every task ID in Part E and a table for ★ gates.
- Checks: standard. Do not touch anything else.

### D1. The engine builds for iOS

**D1.1 Render crate on iOS.**
- In `crates/render/src/` replace every `#[cfg(target_os = "macos")]` with
  `#[cfg(any(target_os = "macos", target_os = "ios"))]` and every
  `#[cfg(not(target_os = "macos"))]` with `#[cfg(not(any(target_os = "macos", target_os = "ios")))]`
  (expected in `lib.rs`, `surface.rs`, `compositor.rs` and about fourteen places in `gpu.rs`).
  Change no code inside the gated blocks. Do not use `target_vendor = "apple"`.
- In `crates/render/Cargo.toml` change the `[target.'cfg(target_os = "macos")'.dependencies]`
  table to `[target.'cfg(any(target_os = "macos", target_os = "ios"))'.dependencies]`. Leave the
  macOS-only dev-dependencies table alone.
- Checks: `grep -rn 'target_os = "macos"' crates/render/src | grep -v 'target_os = "ios"'` prints
  nothing; `rustup target add aarch64-apple-ios aarch64-apple-ios-sim` then
  `cargo clippy --locked --target aarch64-apple-ios -p simple-capture-render -- -D warnings`
  passes; `cargo test --locked -p simple-capture-render` passes; standard checks.

**D1.2 New crate `crates/av-apple` (a move, not a rewrite).**
1. `git mv crates/capture-macos/src/av/{frames,pcm,reader,writer}.rs crates/av-apple/src/` and
   `git mv crates/capture-macos/src/util.rs crates/av-apple/src/util.rs`.
2. `crates/av-apple/Cargo.toml`: package `simple-capture-av-apple`, lib name `sc_av_apple`,
   workspace-inherited package fields, `[lints] workspace = true`. Dependencies under
   `[target.'cfg(any(target_os = "macos", target_os = "ios"))'.dependencies]`:
   `simple-capture-core`, `simple-capture-geometry`, `simple-capture-platform`, `tracing`, `libc`,
   `objc2` (with the features capture-macos uses), `block2`, `objc2-foundation`,
   `objc2-core-foundation`, `objc2-core-media`, `objc2-core-video`, `objc2-core-audio-types`,
   `objc2-av-foundation`, all `.workspace = true`.
3. `crates/av-apple/src/lib.rs`: `#![cfg(any(target_os = "macos", target_os = "ios"))]`;
   `pub mod frames; pub mod pcm; pub mod reader; pub mod util; pub mod writer;`; move
   `DEFAULT_BITS_PER_PIXEL`, `MacWriterFactory` and `MacDecoder` here unchanged from
   `capture-macos/src/av/mod.rs`; re-export what `av/mod.rs` re-exported from `frames`; add
   `pub fn decoder()` and `pub fn writers()` with the same signatures as the ones in
   `sc_capture_macos`.
4. In the five moved files change `pub(crate)` to `pub`. Rename nothing. If a `#[cfg(test)]`
   constant is now needed by non-test code, remove only that attribute.
5. `capture-macos/src/lib.rs`: `mod util;` becomes `pub(crate) use sc_av_apple::util;`;
   `decoder()` and `writers()` delegate to `sc_av_apple`.
6. `capture-macos/src/av/mod.rs`: the four `mod` lines become
   `pub(crate) use sc_av_apple::{frames, pcm, reader, writer};` plus
   `pub use sc_av_apple::{DEFAULT_BITS_PER_PIXEL, MacDecoder, MacWriterFactory};`. Do not edit
   `av/tests.rs`, `av/devices.rs` or anything under `sck/`: their paths resolve through the
   re-exports.
7. Root `Cargo.toml`: add the member and
   `simple-capture-av-apple = { path = "crates/av-apple" }`; add the dependency to
   `crates/capture-macos/Cargo.toml`; add `-p simple-capture-av-apple` to `FAST_PACKAGES` in
   `.github/workflows/ci.yml` and to the list in `scripts/ci/windows-check.sh`. Commit
   `Cargo.lock`.
8. If clippy objects to a newly public item, fix that item or add a one-line
   `#[allow(clippy::<lint>)]` on it. Never a crate-level allow.
- Checks: `git diff -M --stat main` shows the five files as renames;
  `grep -rn 'crate::sck\|super::devices\|objc2_app_kit\|objc2_screen_capture_kit' crates/av-apple/src`
  prints nothing;
  `cargo clippy --locked --target aarch64-apple-ios -p simple-capture-av-apple -- -D warnings`
  passes; `just test-live simple-capture-capture-macos av_live` passes (it runs under the dev host
  and holds the live lock; announce it); standard checks.
- If it fails: if a moved file turns out to need a macOS-only symbol, leave that one function in
  `capture-macos` behind a small wrapper and note it in the ADR. Do not add `cfg(target_os)`
  branches inside the moved files without recording why.

**D1.3 CI keeps the iOS build honest.**
- New `scripts/ci/ios-check.sh`: for `aarch64-apple-ios` and `aarch64-apple-ios-sim`, run
  `cargo clippy --locked --target $T -p simple-capture-geometry -p simple-capture-core
  -p simple-capture-platform -p simple-capture-decode -p simple-capture-render
  -p simple-capture-record -p simple-capture-av-apple -- -D warnings`. Skip with a clear message
  when a target is not installed locally.
- In the `fast` job of `.github/workflows/ci.yml`, macOS leg only, add a step that runs
  `rustup target add aarch64-apple-ios aarch64-apple-ios-sim` and then the script. Do not add the
  iOS targets to `rust-toolchain.toml` (that would install them on Windows and Linux runners).
  The Skia-linked crates (text, player, export) are checked in the iOS repo's CI instead.
- Write the ADR "Engine crates build for iOS" (what moved, the cfg rule, what CI checks).
- Checks: the new step appears and passes in the macOS `fast` job; standard checks.

**★ Gate D1 (owner, 5 minutes).** On `main` after D1.3: `just run`, record ten seconds of
Screen + Camera with the microphone, trim it, export MP4, confirm it plays and shows in the
Library. When it passes, the session writes the merge commit's SHA in `docs/STATUS.md` as
"Engine pin for iOS M0".

### D2. Policy and decisions

**D2.1 SPEC wording and ADRs.** Docs only; user-facing texts (README, PRIVACY, store) change
later, in D6.4, together with the feature.
- `docs/SPEC.md`, the non-negotiable that begins "100% local": replace with "Local first: no
  accounts, telemetry, analytics or update checks, and the app never connects to the internet.
  Recordings move between your own devices only when you ask: over the device link (a direct,
  encrypted connection between your iPhone or iPad and your Mac) or, if you switch it on, iCloud
  Drive in your own Apple account."
- `docs/SPEC.md`, the definition-of-done line "No networking code anywhere": replace with "No
  internet code: no HTTP client, URL loading or web requests anywhere. The only networking code
  is the device link in `apple/SimpleCaptureKit/Sources/SCLink`; Windows and Linux builds contain
  none."
- `docs/SPEC.md` out-of-scope list: remove transcription from it and add "captions on Windows
  and Linux".
- ADRs (titles fixed): "Device link: phone listens, Mac pulls, QR-bootstrapped TLS-PSK";
  "Swift lives in a bundled helper, sc-companion"; "'Never connects to the internet' replaces
  'no networking code'"; "Phone projects use existing source kinds; unreadable projects stay
  visible"; "Captions are text items; recognition per track in recording time". Each follows the
  repo's ADR format and takes its content from Parts D and G.
- **★ Gate D2:** stop with the PR open. The owner reads the SPEC diff and approves or edits the
  wording. Merge only after the owner says yes.

### D3. Helper spike (branch `spike/companion`, never merged)

**D3.1 Prove the helper architecture before building on it.** Build a throwaway
`apple/SimpleCaptureKit` with `sc-companion probe-link [--endpoint H:P]`,
`sc-companion probe-speech --wav F` and `sc-link-fixture`.

| # | Pass criterion |
|---|---|
| P1 | `swift build -c release --arch arm64 --product sc-companion --package-path apple/SimpleCaptureKit` succeeds. |
| P2 | A TLS-PSK echo over loopback, fixture to probe, prints `ok`. |
| P3 ★ owner | From a sandboxed local bundle (`scripts/local-bundle.sh`, with the helper and the two Info.plist keys from D6.1 added on this branch only), with `dns-sd -R Spike _simplecapture._tcp local 50000` running in Terminal: the Local Network prompt names simple-capture, the service is found after Allow, and after the owner turns the permission off by hand the helper reports the denial. |
| P4 | `scripts/mas-build.sh --adhoc` passes with the D6.1 check edits applied on this branch. |
| P5 | `probe-speech` on a WAV made with `say -o` prints word timings and no permission prompt appears. If the speech model is not installed, ask the owner before downloading it. |
| P6 | The helper exits within one second of stdin closing. |

- Go if P1 to P4 and P6 pass. Record the result in the helper ADR with a docs-only PR to `main`.
- If P3 fails (the prompt names the wrong program or never appears): the fallback is the same
  Swift package built as a static library from `app/build.rs`, gated on
  `CARGO_CFG_TARGET_OS == "macos"`, exposing three `@_cdecl` functions (`sc_companion_start(cb)`,
  `sc_companion_send(json)`, `sc_companion_stop()`) that carry the identical JSON messages. That
  is an architecture change: stop and get the owner's yes first.
- If P5 fails because macOS demands a speech permission: stop, do not try another route. Captions
  on the Mac will then need `NSSpeechRecognitionUsageDescription` in
  `app/macos/Info.bundle.plist`, and agents test with canned transcripts only (owner decision).

### D4. SimpleCaptureKit

**D4.1 Package and protocol codec.**
- Create `apple/SimpleCaptureKit/Package.swift` (no `.package(url:` entries, platforms macOS 14
  and iOS 26) with targets `SCLinkProtocol` (Foundation and CryptoKit only: frames, messages,
  errors, path validation, `rev` computation), `SCLink`, `SCSpeech`, executables `sc-companion`
  and `sc-link-fixture` (their `main` bodies wrapped in `#if os(macOS)`), and test targets.
  Library products: `SCLinkProtocol`, `SCLink`, `SCSpeech`.
- Add a `swift` job on `macos-26` to `ci.yml`:
  `swift build --package-path apple/SimpleCaptureKit` and
  `swift test --package-path apple/SimpleCaptureKit`. Add `apple/**/.build/` to `.gitignore`.
- Add section 5 to `scripts/ci/netcheck.sh`; each of these must print nothing:
  `grep -rnI -E 'import Network|NWConnection|NWListener|NWBrowser|NetService|CFSocket' apple --include='*.swift'`
  excluding `apple/SimpleCaptureKit/Sources/SCLink/` and `Tests/SCLinkTests/`;
  `grep -rnI -E 'URLSession|URLRequest|NSURLConnection|CFNetwork|https?://' apple --include='*.swift'`;
  `grep -n '\.package(url:' apple/SimpleCaptureKit/Package.swift`.
- Checks: round-trip tests and golden-byte tests for every message in G.5 pass; path validation
  rejects `..`, absolute and empty-segment paths; standard checks.

**D4.2 Transport.**
- `SCLink` gets `LinkServer`, `LinkClient`, `LinkBrowser`, `PeerStore`, and a `ProjectProvider`
  protocol the phone app implements (list projects, list files, open a file for reading, poster).
  `sc-link-fixture --serve DIR --port 0 --key HEX` serves a folder of projects and prints
  `port=N`.
- Loopback tests (no Bonjour): list, manifest and get; resume from an offset; `changed`; a
  SHA mismatch; a wrong key failing the handshake; `bye{background}` mid-file followed by resume;
  pairing end to end with a fixed secret.
- Checks: `swift test --package-path apple/SimpleCaptureKit --filter SCLinkTests` passes;
  `grep -rn NWBrowser apple/SimpleCaptureKit/Tests` prints nothing; standard checks. Record the
  merge SHA in `docs/STATUS.md` as "Engine pin for iOS M9".

**D4.3 Helper and Rust wrapper (not bundled yet).**
- `sc-companion link` implements G.6.
- `crates/helpers/src/locate.rs`: add `HelperKind::Companion` (name `companion`, override
  `SC_COMPANION`); in debug builds look in
  `apple/SimpleCaptureKit/.build/arm64-apple-macosx/release/sc-companion`.
- New `crates/helpers/src/jsonl.rs`: `JsonLines::spawn(path, args)`, `send(&Value)`, a reader
  thread feeding an `mpsc::Receiver<Value>`, kill on drop.
- Checks: a macOS-only Rust test (skipped with a printed reason when the helper binary is absent)
  drives the helper against `sc-link-fixture` through `SC_LINK_ENDPOINT` and `SC_LINK_KEY` and
  pulls a project byte-identically; standard checks. Windows and Linux compile unchanged.

### D5. Phone projects on the desktop (all three OSes)

**D5.1 Damaged or newer projects stay visible.**
- `crates/core/src/project.rs`: add `ProjectV1::missing_files(&self, dir) -> Vec<String>` (the
  `file` of every track whose path does not exist).
- `app/src/library.rs`: `ProjectSummary` gains `unreadable: Option<String>`; `list` returns an
  entry for a `.sc` folder that fails to load instead of dropping it.
- UI: mirror the field in `ui/src/lib/appinfo.ts` and `ui/src/lib/mock.ts`;
  `ui/src/routes/Library.svelte` shows such a project greyed out with only Show and Move to Trash.
- `editor_open` in `app/src/editor.rs` returns "This recording is missing files: …" when
  `missing_files` is not empty.
- Checks: new unit tests for both; `pnpm --dir ui test`; standard checks.

**D5.2 "Add from folder…".**
- New `app/src/import.rs` (all OSes): `land(part, root, from) -> Result<PathBuf, String>` runs
  `ProjectV1::load`, requires `missing_files` to be empty, applies the duplicate rule in G.5,
  names the folder the way `sc_core::folder::create_project_dir` does, and renames it into the
  Library. `sweep(root)` deletes `.part` folders older than 7 days. The Library listing must skip
  `.sc-incoming`.
- New `app` action `library_import` (in `app/src/about.rs`, alongside the other `library_*`
  actions): the user picks a `.sc` folder; it is copied into `.sc-incoming/<id>.part/` and landed.
  Library footer button "Add from folder…".
- Checks: unit tests for `land` on all OSes (duplicate id, missing track, same-volume rename);
  UI test for the button; standard checks.

**D5.3 A phone-made fixture (needs iOS M2).**
- Copy the fixture the iOS repo produces with `just fixture` (synthetic frames whose colour
  encodes the frame index, 2 s, 320×180, under 200 KB in total) to
  `crates/tracks/tests/fixtures/phone-v1.sc/`. Never a real recording.
- Tests: `ProjectV1::load` accepts it; `phone_fixture_decodes` decodes the frame at 1.0 s and
  the last frame and checks the encoded index, on macOS, Windows and Linux.
- If Windows or Linux decode the wrong frame: in `crates/tracks/src/reader.rs` use the track's
  frame rate filter for these tracks instead of passthrough timestamps, and record it in an ADR.
- Checks: standard, with the full CI matrix green.

### D6. The device link in the Mac app

From the moment D6.1 merges until the D6 gate passes, the top of `docs/STATUS.md` says
"RELEASE HOLD: device link in progress". Do not tag a release during the hold.

**D6.1 Bundle, sign, check.**
- `scripts/stage-helpers.sh`: on macOS build the helper (the P1 command) and copy it to
  `app/binaries/sc-companion-$triple`; exempt it, by name, from the LGPL string check.
- `app/tauri.bundle.macos.conf.json`: add `binaries/sc-companion` to `externalBin`.
- `app/macos/Info.bundle.plist`: `NSLocalNetworkUsageDescription` = "simple-capture uses the
  local network only to copy recordings from your own iPhone or iPad." and `NSBonjourServices` =
  [`_simplecapture._tcp`].
- `scripts/mas-check.sh`: apply the LGPL check only to `sc-ffmpeg` and `sc-ffprobe`; for
  `sc-companion` assert `nm -u` shows no `NSURLSession` or `CFNetwork`; expect the helper in the
  executables list; expect the two new Info.plist keys.
- Checks: `scripts/mas-build.sh --adhoc` ends by printing the `.pkg` path;
  `scripts/mas-check.sh --entitlements` passes unchanged; the `package` workflow builds every
  installer on a test run. Do not touch any entitlements plist or `scripts/macos-sign.sh`. If
  `package.yml` or `app-store.yml` needs a step so the runner can build the helper, that one edit
  is in scope for this task.

**D6.2 App glue.**
- New `app/src/link.rs` (`#[cfg(target_os = "macos")]`; on other OSes a stub whose actions
  return `{"available": false}`). Spawn the helper only on `link_open`, never at launch (an
  unprompted Local Network alert is a bug). Kill it on `link_close` when no pull is running.
- `app` actions: `link_open`, `link_close`, `link_pair_begin`, `link_pair_cancel`,
  `link_projects`, `link_pull`, `link_cancel`, `link_forget`. Events through `Core::emit`:
  `link-changed`, `link-progress`, and `library-changed` after a landing. A finished pull calls
  `import::land`.
- Checks: the D4.3 integration test extended to land into a temporary Library root; unit tests
  for the stub on Windows and Linux; standard checks.

**D6.3 Library UI.**
- `ui/src/routes/Library.svelte`: footer button "Copy from iPhone or iPad…" (macOS only).
- New `ui/src/components/library/LinkSheet.svelte` with these states: pairing (QR drawn as SVG
  from the module matrix, with a countdown), device list, project grid with posters and
  "Already on this Mac" badges, progress, paused ("open simple-capture on your iPhone"), denied
  ("Allow simple-capture under Privacy & Security > Local Network"; never open System Settings
  for the user), error.
- Extend `ui/src/lib/appinfo.ts`, `ui/src/lib/mock.ts`, `ui/tests/library.test.ts`.
- Checks: `pnpm --dir ui test` and the mock flow pass; no `set_focus` or activation calls;
  standard checks.

**D6.4 The words users read.**
- Use one sentence everywhere: "the app never connects to the internet". Update `README.md`
  (intro and Privacy section), `docs/PRIVACY.md`, `CHANGELOG.md`, the About text in
  `app/src/about.rs`, and `appstore/review.json` (replace both "makes no network connections"
  phrases, add a LOCAL NETWORK section saying the prompt appears only from Library > Copy from
  iPhone or iPad and can be skipped, list `sc-companion` under helpers). Add one paragraph each
  on the device link, the speech-model download ("macOS may download a speech model from Apple;
  your audio is never sent") and iCloud (off by default) to `docs/PRIVACY.md`.
- `appstore/check.py`: the banned network claim becomes "no network" / "no networking" with the
  message "say the app never connects to the internet"; require that phrase in the review notes;
  update `scripts/asc/test_asc.py` to match. Keep the rule that the Mac listing must not say
  "iOS" ("iPhone" and "iPad" are fine). Add the `sc-companion` row to `docs/LICENSES.md`.
- Checks: `python3 -I appstore/check.py` and `python3 -I -m unittest scripts/asc/test_asc.py`
  pass; `grep -rn "no network connections\|no networking code" README.md docs/PRIVACY.md appstore app/src`
  prints nothing; standard checks.

**D6.5 Manual test script.** Add to `docs/MANUAL_TEST.md`: Device link DL0 to DL12 (pair, wrong
QR, expired QR, pull, phone backgrounded mid-pull, resume, Local Network denied, cable, two
phones, forget, duplicate, low disk) and Phone projects PH0 to PH4 (including a manual copy on
Windows or Linux).

**★ Gate D6 (owner, with an iPhone running the M9 build).** Run DL0 to DL12 on the locally built
signed bundle (`scripts/local-bundle.sh`), never under the dev host (it has no Local Network
strings). Then open a pulled project, edit it, and export it as WebM and as GIF. Passing lifts
the release hold.

### D7. Captions on the Mac

**D7.1 Captions core (all OSes).** New `crates/core/src/captions.rs` exactly as G.7 (`Word`,
`to_timeline`, `group`, `fingerprint`). Checks: `cargo test -p simple-capture-core captions`
passes table tests covering cuts, speed 2×, a duplicated clip, sentence breaks, the 300 ms
minimum and no overlaps; standard checks. Record the SHA for iOS M10.

**D7.2 Speech in the helper.** `SCSpeech.Transcriber` (SpeechAnalyzer, word time ranges, model
status and download through `AssetInventory`), `sc-companion transcribe` and
`sc-companion locales` (G.6). The package still supports macOS 14, so everything that touches
SpeechAnalyzer is marked `@available(macOS 26.0, iOS 26.0, *)` and the helper answers
`unsupported` on older systems. Checks: Swift tests run with a fake recognizer; a real run on a
`say`-generated WAV is done once by hand and its output pasted into the PR; standard checks.

**D7.3 Editor.**
- New `app/src/captions.rs` plus `editor` actions `captions_status`, `captions_generate`
  (modelled on `editor_silences`: writes `thumbs/speech-<track>.wav` from the track audio, runs
  the helper, caches the transcript, deletes the WAV; events `captions-progress`,
  `captions-ready`), `captions_apply`, `captions_remove`. Windows and Linux return
  `{"available": false}`.
- New `ui/src/components/editor/CaptionsPanel.svelte`, modelled on `SilencePanel.svelte`:
  language, "Download from Apple" when the model is missing, Generate, Regenerate (when the
  fingerprint differs), Remove.
- Checks: with `SC_CAPTIONS_FAKE` a test drives generate, apply, undo (one step restores the
  previous document) and remove; editing a caption's text keeps its `caption` key;
  `pnpm --dir ui test`; standard checks.

**D7.4 Docs.** `docs/MANUAL_TEST.md` Captions CP0 to CP8; README feature list; PRIVACY paragraph.

**★ Gate D7 (owner).** Generate captions on a real recording, edit the timeline, regenerate,
export, on macOS 26.

### D8. Release support

**D8.1** Add an "iPhone and iPad" section to `docs/RELEASING.md` (the path in M11), and an
"iPhone and iPad" section to `docs/PRIVACY.md` (the store's privacy link points there): camera,
microphone, saving exports to Photos, the local network, and that device backups made by iOS can
include recordings. Add tests to
`scripts/asc/test_asc.py` proving `next-build`, `prepare` and `submit` ignore `IOS` versions and
builds. Do not extend `scripts/asc/asc.py` to iOS: the first iOS releases go through Xcode's
tools, and metadata is entered by hand.

### D9. iCloud outbox on the Mac (optional, last)

**D9.1** Only after the owner asks for it and has done the iCloud owner steps (A.3). New
`app/src/icloud.rs` using file APIs only (ubiquity URL, `NSMetadataQuery`, `NSFileCoordinator`)
through objc2; no Rust networking. `entitlements.appstore.plist` gains the three iCloud keys;
`mas-check.sh --entitlements` changes from "base plus exactly two keys" to "base plus an exact
allow-list of five"; the base plist stays profile-free so the DMG is unchanged. ADR "iCloud
Outbox, App Store edition only" amends ADR-058 in the same PR. Library gets an "In iCloud"
section that lands through `import::land`. **★ Gate D9** with the phone's M12 build.

## Part F. iPhone and iPad workstream (repo: simple-capture-ios)

Every task ends with `just check` green and a push, unless it says otherwise. "Simulator" always
means the headless `sc-iphone` device from `just doctor`. Anything marked **device** cannot be
claimed by an agent; it is checked by the owner at the milestone's ★ gate using the Lab screen or
`docs/MANUAL_TEST.md`. The owner may tell a session to carry on past the M3 and M4 gates and check
M3 to M5 together. If a milestone needs a desktop task that has not merged, or a task seems to
need a desktop change Part E does not list, stop and write it under "Blocked" or "Questions for
the owner"; never work around it inside `engine/`.

| Milestone | Result | Needs from the desktop repo |
|---|---|---|
| M0 ★ | Toolchain proven: Rust engine runs inside a SwiftUI app, every big risk measured | D1 merged |
| M1 ★ | Library and playback of a project | |
| M2 ★ | Recording with two cameras and microphone | |
| M3 ★ | Editor: timeline and clip edits | |
| M4 ★ | Editor: camera, frame, sound | |
| M5 ★ | Editor: text, blur, silences | |
| M6 ★ | Export to Photos and Files | |
| M7 ★ | Import from Photos; add yourself afterward | |
| M8 ★ | iPad layout, keyboard, any window size, accessibility, polish | |
| M9 ★ | Copy to Mac | D4.2 merged; gate shared with D6 |
| M10 ★ | Captions | D7.1 and D7.2 merged |
| M11 ★ | App Store release | D8; owner store steps |
| M12 ★ | iCloud outbox (optional) | D9; owner iCloud steps |

### M0. Foundations and spikes

Spikes are not throwaway: S1 to S4 become the real build, and S5 to S9 become Lab items the owner
runs on a device. Each spike has a pass criterion and a prescribed fallback; using a fallback
needs an ADR.

**M0.1 Repo skeleton.** Create `CLAUDE.md` (Part C sections C.1 to C.3 and C.5 to C.7, plus "The
plan is docs/PLAN.md; it is frozen"), `README.md` (three lines), `.gitignore` (`build/`,
`rust/target/`, `app/*.xcodeproj`, `app/Sources/EngineFFI/*.swift`, `.DS_Store`),
`docs/STATUS.md` (a checklist of every Part F task ID, a ★ gate table, "Questions for the owner",
"Blocked"), empty `docs/DECISIONS.md`, `docs/MANUAL_TEST.md`, `docs/PORTED_FROM.md`, the
`justfile` and `scripts/doctor.sh`. Set the LICENSE copyright line to match the desktop repo's.
Check: `just doctor` exits 0, or prints an owner fix from Part A and the session stops.

**M0.2 Engine submodule.**
`git submodule add https://github.com/thtmnisamnstr/simple-capture.git engine`, then check out
the commit recorded as "Engine pin for iOS M0" in the desktop repo's `docs/STATUS.md`
(`/Users/gavin/Documents/Development/simple-capture/docs/STATUS.md`, or the same file on GitHub).
Checks: `test -f engine/crates/av-apple/Cargo.toml`;
`git -C engine merge-base --is-ancestor HEAD origin/main`. If `engine/crates/av-apple` does not
exist, task group D1 has not merged: write "Blocked: waiting for D1" and stop.

**M0.3 Spike S1: Cargo wiring.** Create `rust/` exactly as D.2, with `sc-mobile` depending only
on `simple-capture-core` for now. Seed the lock file as in `engine-bump` step 3.
Pass: `cargo metadata --format-version 1` exits 0 and `cargo tree -p sc-mobile` shows
`simple-capture-core` from `engine/crates/core`; a trivial host test passes.
If it fails: switch the engine crates to git dependencies pinned with `rev` to the same commit as
the submodule (workspace inheritance is supported there) and keep the submodule for fonts, the
Swift package and reference.

**M0.4 Spike S4: UniFFI, xcframework, app skeleton.** `sc-mobile` exports one function
(`engine_version`), one object with a method, and one foreign callback trait that Rust calls from
a spawned thread. Add `rust/uniffi-bindgen`, `scripts/build-rust.sh`, `scripts/gen-xcode.sh`,
`app/project.yml`, and a one-screen SwiftUI app that shows the version string.
Pass: `just build` succeeds; `just test-sim` runs a test that calls all three and passes; no
"API checksum mismatch" at start-up; `just sim-shot hello` shows the version.
If it fails: pin `uniffi` to `=0.32.2`; then assemble the header and modulemap by hand; last
resort a hand-written `extern "C"` API that passes JSON strings and one callback pointer (tell
the owner).

**M0.5 CI.** `.github/workflows/ci.yml` on `macos-26`, actions pinned by commit SHA exactly as the
desktop repo pins `actions/checkout` and `actions/cache` (no other actions). Steps: checkout with
submodules; select the newest installed Xcode with `xcode-select`; cache `rust/target` keyed on
`rust/Cargo.lock` and the engine SHA (a cold Skia build takes 20 to 40 minutes: timeout 150);
`just doctor`; `just check`. Add `deny.toml` copied from `engine/deny.toml` with the target list
changed to the three Apple targets. Check: the workflow is green on `main`.

**M0.6 Spike S2: Skia and text.** Add `simple-capture-text`. A debug-only FFI function
`text_smoke(fonts_dir)` renders Latin text and one colour emoji through the engine's text engine
with the bundled fonts.
Pass: both iOS targets link; the Skia build's `args.gn` contains `skia_use_freetype=true` and
`skia_enable_fontmgr_custom_empty=true`; a simulator test finds non-background pixels in both the
letter area and the emoji area.
If it fails: first confirm `FORCE_SKIA_BUILD=1` reached cargo (run through `just`). If
`FontMgr::custom_empty()` will not link on iOS, the fix is a desktop PR adding one
`#[cfg(target_os = "ios")]` site in `crates/text/src/fonts.rs` that builds the font manager from
the same font files, recorded as a known rendering-parity gap.

**M0.7 Spike S3: time-stretch library.** Add `simple-capture-player` with the `output` feature.
Pass: `sc-mobile` builds for both iOS targets (this compiles `signalsmith-stretch` through
bindgen).
If it fails: keep the `BINDGEN_EXTRA_CLANG_ARGS_aarch64_apple_ios_sim` line from D.2; then add
`-isysroot $(xcrun --sdk iphonesimulator --show-sdk-path)` in `build-rust.sh`; last resort a
`[patch.crates-io]` to a vendored copy with checked-in bindings (ask the owner).

**M0.8 Spike S5: wgpu on a `CAMetalLayer`.** Lab item "Render": an animated test pattern at
60 fps through the engine's compositor into the Metal view of G.2, surviving rotation and ten
background/foreground cycles.
Pass in the simulator: `just sim-shot lab-render` shows the pattern; a UI test backgrounds and
foregrounds the app ten times with no crash and the frame counter still advancing.
Simulator-only fallback: read frames back as RGBA into `layer.contents`. **Device:** correct
picture, no Metal validation errors, resumes after foreground. A device failure is a blocker:
stop and tell the owner.

**M0.9 Spike S7: audio clock.** Lab item "Audio clock": cpal `Playback` on a synthetic project
with a click track; Swift sets the `AVAudioSession` category to `.playback`.
Pass: in the simulator `now_tl` stays within ±20 ms of wall-clock time over 60 s. **Device:**
audible, same tolerance, survives a route change, an interruption followed by `audio_reset`, and
background/foreground.
If it fails: an `AVAudioEngine` with an `AVAudioSourceNode` that pulls samples through
`extern "C" fn sc_audio_pull(handle, *mut f32, frames) -> u32`; the clock is frames pulled minus
`outputLatency`.

**M0.10 Spike S9: in-process export.** Lab item "Export": a synthetic project through
`ExportRun` into an H.264 MP4 written by AVAssetWriter.
Pass in the simulator: `AVURLAsset` reports one `avc1` track of the planned size and frame rate,
duration within one frame, BT.709 tags, AAC 48 kHz stereo within 21 ms of the video, and frame 0
within 4/255 of the engine's own RGBA render. **Device:** at least 1× real time at 1080p30, and
five background interruptions still end in a valid file.
If the byte copy is the bottleneck: add an `extern "C"` function that fills locked pixel-buffer
planes directly.

**M0.11 Spike S6: decode on a device.** Lab item "Decode": the app writes a 10 s 1080p HEVC clip
from synthetic frames, then plays it through `sc_av_apple::decoder()` as the camera layer
(zero-copy) and as the main layer (upload). **Device** pass: at least 30 fps, memory flat for
60 s, pixels within 3/255 of the CPU path. Compiles and runs at reduced size in the simulator.
If zero-copy import returns nothing, the engine already falls back to an upload; accept it if
30 fps still holds.

**M0.12 Spike S8: two cameras.** Lab item "Two cameras": back camera, front camera and microphone
for 60 s through three writers and one clock, then `finish`. The item reports `hardwareCost`,
dropped frames, each track's duration, and thermal state. **Device** pass: `hardwareCost` under
1.0, dropped under 1%, track durations within 33 ms of each other, thermal state below serious
after 5 minutes. (The real writers and assemble code arrive in M2; here the simplest version that
measures is enough.)
Fallback ladder: both cameras 1080p30, then front camera 720p, then one camera plus "add yourself
afterward" as the only way to get both.

**M0.13 Spike S10: signing under the shared bundle ID.** Owner step: `just device` with an iPhone
connected. Pass: the app installs and launches as `com.simplecapture.desktop`.
If Xcode refuses the identifier for iOS: the owner adds the iOS platform to the App Store record
or creates the iOS profile by hand. If Apple will not allow it at all, the owner decides whether
to ship under a second bundle ID (which gives up the shared listing). A temporary identifier may
be used locally to keep other spikes moving but is never committed.

**★ Gate M0 (owner, iPhone, about 30 minutes).** `just device`, open Lab, run Render, Audio
clock, Decode, Two cameras and Export; all show PASS. The session records the numbers in
`docs/STATUS.md`.

### M1. Engine session, Library and playback

- **M1.1 Port the session layer.** Follow D.4 file by file; fill in `docs/PORTED_FROM.md`.
  Implement `Engine` and `EditorSession` from G.2. Host tests on a synthetic `.sctrk` project
  (`SyntheticPlatform`): open, apply each kind of `EditOp`, undo, redo, autosave writes
  `project.json`, reopen gives the same document.
- **M1.2 Demo project.** `Engine::app("debug_make_demo")` (debug only) creates a synthetic
  two-track project with a click track in the projects folder. Host test.
- **M1.3 Swift engine layer.** `EngineClient` actor, event hub, and the mirrors with both kinds of
  fixture test from G.4. Check: a deliberately removed Swift field makes the round-trip test fail
  (prove it once, then restore it).
- **M1.4 Library screen** (D.8) with rename, delete with confirmation, empty state, and the
  launch-argument router. Check: `just sim-shot library` in light, dark and the largest text size
  with `-scDemo 1`; a UI test renames and deletes.
- **M1.5 Player.** Metal preview through `attach_layer`, play/pause, scrubber, time display,
  audio, and every lifecycle rule in D.6. Checks: a UI test opens the demo, plays two seconds and
  sees the playhead advance; ten background/foreground cycles while playing leave it playable.
- **M1.6** Write the Library and Playback sections of `docs/MANUAL_TEST.md`.

**★ Gate M1 (device).** The demo project plays smoothly with sound in sync; rotate the phone;
leave and return to the app; rename and delete.

### M2. Recording

- **M2.1 `assemble.rs`** (`begin`, `finish`, `discard`) exactly as G.1. Host tests: `.sctrk`
  tracks; real `.mov` tracks written on the Mac by `sc_av_apple::writers()`; a **sync test**
  (video frames encode their index, audio has a click at a known time; opened through the player,
  the click lands within one frame of its video frame, for tracks with non-zero start offsets);
  a **recovery test** (`begin`, write partial track files, drop everything, run
  `sc_record::recovery::scan`: the project is `recovered` and opens).
  If recovery needs a journal: have `begin` write a minimal `journal.jsonl` through
  `sc_core::journal`, and record it in an ADR.
- **M2.2 `RecordingClock`** (G.3) with table-driven unit tests: no pause, one pause, two pauses,
  samples inside a pause, an audio buffer straddling a pause edge, samples before `t0`.
- **M2.3 `TrackWriter`.** Read `engine/crates/av-apple/src/writer.rs` (`Common::new`,
  `VideoWriter::create`, `AudioWriter::create`) and mirror every setting: file type, fragment
  interval, codec, bitrate rule (`DEFAULT_BITS_PER_PIXEL`), keyframe interval, colour properties,
  real-time flag, audio format. List each setting and its value in an ADR. Simulator test: write
  three seconds of synthetic video and audio; the engine's `probe` (through a debug FFI call)
  reports the expected codec, size, duration and fragment layout.
  If the simulator cannot encode HEVC: use H.264 in the simulator only
  (`#if targetEnvironment(simulator)`) and say so in the ADR; devices always use HEVC.
- **M2.4 Recorder.** `CaptureSource` protocol, `SyntheticCaptureSource`, and a `Recorder` state
  machine (idle, starting, recording, paused, finishing, done, failed). Simulator test: record
  three seconds of synthetic two-camera input with a pause in the middle; the project opens in an
  `EditorSession`, plays, and its duration excludes the pause.
- **M2.5 `CameraCaptureSource`.** `AVCaptureMultiCamSession` when `isMultiCamSupported`, the
  format ladder from M0.12, `hardwareCost` at or under 1.0, one-camera modes otherwise;
  microphone through the same session; upright frames; 8-bit `420v`, HDR off. Compiles for
  device and simulator; behaviour is a gate item.
- **M2.6 Record screen** (D.8): permission explainers before the system prompts and a clear
  denied state; mode switch; microphone toggle and level meter; elapsed time; pause and resume;
  orientation lock while recording; the free-space, thermal and interruption rules of D.6.
  Info.plist: `NSCameraUsageDescription` "simple-capture uses the camera to record video.",
  `NSMicrophoneUsageDescription` "simple-capture uses the microphone to record sound with your
  video." Check: UI test of the whole flow on the synthetic source; screenshots.
- **M2.7 Recovery in the UI.** A take interrupted by a crash appears in the Library with a
  "Recovered" badge. Simulator test: start a synthetic take, terminate the app with
  `xcrun simctl terminate`, relaunch, find the project.
- **M2.8 `just fixture`.** A host test (`cargo test -p sc-mobile make_phone_fixture -- --ignored`)
  writes `build/fixtures/phone-v1.sc` through `assemble` and `sc_av_apple::writers()`: HEVC,
  320×180, 2 s, frame-index colours, a click track, under 200 KB. This is the input to desktop
  task D5.3.

**★ Gate M2 (device).** Record five minutes with two cameras, pausing twice. Record with each
single camera. Record in portrait and in landscape. Take a phone call or open Control Center
mid-take. Force-quit mid-take and see "Recovered". Copy one take to the Mac (Files or AirDrop)
into the Library folder and open it in the Mac app: picture, bubble and sound in sync at the
start and at the end.

### M3. Editor: timeline and clip edits

- **M3.1 Editor shell:** open a session, preview, transport, title rename, Undo and Redo bound to
  the session state, flush on close.
- **M3.2 Timeline view** (the custom `UIView` of D.8): video lane with thumbnails and audio lane
  with waveform peaks from `editor-media`, playhead, pinch zoom, pan, tap to seek, scrub. The
  pixel/time and snapping maths are ported from `engine/ui/src/lib/editor.ts` with unit tests
  ported from the matching desktop UI tests.
- **M3.3 Clip edits**, each sending the desktop's `EditOp`: select, split at the playhead, trim
  by dragging an edge (snapping, with a haptic tick), ripple delete, range delete, duplicate,
  reorder by long-press drag, copy, cut, paste, speed (the engine's `SPEEDS`), mute. Check: one UI
  test per edit on the demo project asserting the document changed as expected and that Undo
  restores it.
- **M3.4** Editor section of `docs/MANUAL_TEST.md`: take each editor case from
  `engine/docs/MANUAL_TEST.md` and rewrite it for touch.

**★ Gate M3 (device).**

### M4. Editor: camera, frame, sound

- **M4.1 Camera bubble:** select it in the preview, drag to move, pinch to resize, options from
  `CameraKey` (shape, mirror, hidden), keyframes at the playhead (add, delete), unlink the camera
  track and slide its clips. Preview coordinates use the ported `stage::fit` and
  `engine/ui/src/lib/geometry.ts`.
- **M4.2 Frame panel:** aspect (Original, 16:9, 4:3, 1:1, 4:5, 9:16), background (solid,
  gradient, image chosen with the photo picker and stored through `background_image`), Fit or
  Fill for the whole video and per section.
- **M4.3 Sound panel:** volume and mute per track.
- Checks: UI tests per control with Undo; round-trip fixtures for `CameraKey`, `Canvas` and
  `SegmentFraming`; screenshots.

**★ Gate M4 (device).**

### M5. Editor: text, blur, silences

- **M5.1 Text:** add, edit in place on the preview, move, resize and rotate with gestures, timing
  on a text lane, and a style panel with every control the desktop has (bundled font families,
  size, weight, colour, outline, shadow, glow, box, gradient, alignment, layer order, in/out/loop
  animations, presets), ported from `engine/ui/src/lib/text.ts` and the desktop text panel.
  Check: the `TextItem` round-trip fixture; a UI test that adds text, restyles it and undoes.
- **M5.2 Blur and black boxes:** draw on the preview, resize, timing lane, style.
- **M5.3 Remove Silences:** the desktop panel's behaviour (`silences` action, suggested
  threshold, list, apply as one edit).

**★ Gate M5 (device): the whole editor checklist in `docs/MANUAL_TEST.md`.**

### M6. Export

- **M6.1 `export_run.rs`** and the `ExportStore` port (G.2). Host tests on a synthetic project:
  frame count equals the plan, audio sample count equals `mix_samples`, NV12 buffer sizes,
  cancel, restart, and rejection of every format outside the whitelist.
- **M6.2 Swift writers:** the AVAssetWriter pull loop (H.264 and HEVC, AAC, BT.709 tags) and the
  ImageIO GIF writer. Simulator tests validate outputs against the M0.10 criteria.
- **M6.3 Export sheet** (D.8): formats, quality presets, size and time estimate from
  `export_estimate`, destination Photos or Files, progress, Cancel, screen kept awake, the
  background rule of D.6, clear success and failure messages. Info.plist:
  `NSPhotoLibraryAddUsageDescription` "simple-capture saves the videos you export to your photo
  library."
- **M6.4** Last-used settings per format and named presets, as on the desktop.

**★ Gate M6 (device).** Export a five-minute two-camera edit with text: H.264 MP4 to Photos,
HEVC MOV to Files, a ten-second GIF. Leave the app mid-export and come back. Speed at least 1×
real time at 1080p30. The files play in Photos and on the Mac.

### M7. Import, and add yourself afterward

- **M7.1 Import transcoder:** the photo picker hands over a file; `AVAssetReader` with a video
  composition (which applies the clip's rotation and converts to 8-bit SDR BT.709) feeds the same
  `TrackWriter`s; all audio tracks are mixed to one 48 kHz stereo track; progress and cancel;
  then `begin`/`finish` with the import rows of G.1. Simulator tests on generated clips: rotated
  90°, H.264 source, 60 fps, with and without audio.
- **M7.2 Import sheet** (D.8) with the free-space rule and clear errors.
- **M7.3 `add_tracks`** in Rust with host tests: the preconditions, the `mic-2` case, and proof
  that the timeline audio mixes two microphone tracks. If two microphones do not mix correctly,
  offer the feature only for projects without a microphone track and record that in an ADR.
- **M7.4 Add Yourself flow** (D.7, G.3): confirm, play the clip, record front camera and
  microphone, headphone rule, append, reopen the editor.

**★ Gate M7 (device).** Import a built-in screen recording made in portrait with microphone
sound, an HDR camera video, and a landscape 4K 60 fps clip. Add yourself to the screen recording
with and without headphones. Check sync, then open the result on the Mac.

### M8. iPad, keyboard, any window size, accessibility, polish

- **M8.1** Regular-width editor layout (D.8): inspector column and the tall all-lanes timeline.
- **M8.2** Hardware keyboard shortcuts and pointer hover; the shortcut table in
  `docs/MANUAL_TEST.md`.
- **M8.3** Any window size: iPad multitasking widths and iPhone Duo (use its simulator device if
  the runtime has one). Check: `just sim-shot` of Library, Editor and Record at six sizes.
- **M8.4** Accessibility: a UI test runs `performAccessibilityAudit()` on every screen; VoiceOver
  order is sensible; largest text size screenshots; Reduce Motion respected.
- **M8.5** Settings: recording defaults, Storage, About with licenses generated by `cargo about`
  from the workspace (bundled fonts under OFL and Apache-2.0 included; no FFmpeg or gifski
  entries, the phone app has neither).
- **M8.6** App icon made from the desktop icon artwork in `engine/app/icons`, launch screen,
  display name "simple-capture".

**★ Gate M8 (iPhone and iPad, with a keyboard).**

### M9. Copy to Mac

- **M9.1** `just engine-bump` to the "Engine pin for iOS M9"; add the `SimpleCaptureKit` local
  package to `project.yml`; `scripts/netcheck.sh` allows networking imports only under
  `app/Sources/Link/`.
- **M9.2 `ProjectProvider`:** project list from the engine's Library JSON, file lists, the hash
  cache (hash when a take is finalized, cached by path, size and modified time), poster JPEG,
  and state (`recording` while the recorder runs, `busy` while that project is open in the
  editor).
- **M9.3 Link service and UI** (G.5): listener only in the foreground and only when Copy to Mac
  is on; the link key in the Keychain; pairing by scanning the Mac's QR code (a debug-only "paste
  code" field for simulator tests); list of paired Macs; Forget All Macs; screen kept awake while
  connected; live status; "On your Mac" badges. Info.plist: `NSLocalNetworkUsageDescription`
  "simple-capture uses the local network only to copy your recordings to your own Mac.",
  `NSBonjourServices` [`_simplecapture._tcp`]. The listener must not start before the user turns
  the feature on, so the Local Network prompt appears in context.
- **M9.4 Tests:** in the simulator, a `LinkClient` in the test process pairs with the app's
  server over loopback using a fixed secret, lists, pulls the demo project and compares bytes;
  resign-active sends `bye{background}`.

**★ Gate M9 is Gate D6:** one sitting with the phone and the Mac (the DL cases in the desktop
repo's `docs/MANUAL_TEST.md`).

### M10. Captions

- **M10.1** `just engine-bump` to the commit with D7.1 and D7.2. Port the caption session actions
  from the desktop's `app/src/captions.rs`. On the phone `captions_audio` writes the WAV and
  returns its path, Swift runs `SCSpeech.Transcriber`, and `captions_apply` takes the transcript.
- **M10.2** Find out on a real run whether iOS asks for speech-recognition permission for
  `SpeechAnalyzer` on a file. If it does, add `NSSpeechRecognitionUsageDescription`
  "simple-capture turns the speech in your recording into captions on this device." and tell the
  owner.
- **M10.3 Captions panel:** language, "Download from Apple" when the model is missing, Generate
  with progress, Regenerate, Remove; captions restyle like any text.
- **M10.4** Tests with a fake transcript (generate, one-step undo, remove, edit keeps the
  `caption` key); the `TextItem` round-trip fixture gains a `caption`.

**★ Gate M10 (device).** Caption a two-minute take, fix a word, cut a clip, regenerate, export,
then pull the project to the Mac and see the same captions.

### M11. App Store release

- **M11.1** `PrivacyInfo.xcprivacy`: no tracking, no collected data, and the required-reason API
  entries the binary actually uses (file timestamps, disk space, system boot time, user
  defaults). `ITSAppUsesNonExemptEncryption` false (the link uses the OS's TLS).
- **M11.2** Version starts at 0.1.0 to match the Mac app, unless the owner says otherwise.
  `README.md`, `CHANGELOG.md`, the full `docs/MANUAL_TEST.md`, `docs/RELEASING.md`.
- **M11.3** Store text under `appstore/ios/` (description, keywords, promotional text, review
  notes), in plain language. It must not claim the app records the screen; it says the app edits
  screen recordings made with the iPhone's or iPad's built-in recorder. Screenshots at the
  required iPhone and iPad sizes from the simulator with demo content (`just store-shots`).
- **M11.4** `just archive` (`xcodebuild archive` for generic iOS) and `just export-ipa`
  (`-exportArchive`, method `app-store-connect`). Uploading is an owner step.
- **Owner steps:** see A.3.

**★ Gate M11.** The owner installs the TestFlight build on an iPhone and an iPad, runs the smoke
list in `docs/MANUAL_TEST.md`, and submits for review.

### M12. iCloud outbox (optional)

Only when the owner asks, after the iCloud owner steps in A.3. This is the first time the app
gets an entitlements file. A Settings switch (off by default) with an honest explanation; copy
finished projects to the outbox with progress; the purge and quota rules of G.8; tests against an
injected folder instead of real iCloud. **★ Gate M12** together with D9.

## Part G. Specs both sides implement

### G.1 A project made on the phone (`rust/sc-mobile/src/assemble.rs`)

A phone project is an ordinary version-1 project: same folder name pattern, same `project.json`
schema, no new enum variants, no new container or codec strings. It must load with
`ProjectV1::load` in desktop 0.1.0 unchanged. `assemble.rs` uses only public `sc_core`,
`sc_platform` and `sc_record` API and takes `&dyn Decoder`, so host tests can use `.sctrk` tracks.

**Functions**

- `begin(projects_dir, spec) -> { id, dir, files }`. Calls `sc_core::folder::create_project_dir`,
  creates `tracks/`, takes the `ProjectLock`, and writes `project.json` built from
  `ProjectV1::new_recording(id, title, created_at, app_version, ClockKind::MachHost)` in state
  `recording`, with every track declared and one open segment `s0` (`end_rec_ns: None`). Returns
  the absolute path each Swift writer must write to. Because the project exists on disk in state
  `recording` before the first frame, a crash is recovered by the existing
  `sc_record::recovery::scan` at the next launch.
- `finish(dir, result, decoder) -> summary`. `result` is
  `{ t0_host_ns, tracks: { <track id>: { first_sample_rec_ns, frames, dropped } } }`.
  Probes every file with `decoder.probe`. If the main track is unreadable: return an error and
  leave the state `recording` (recovery will handle it). If an optional track is unreadable: drop
  the track, its overlay and its mix entry, and return a warning. Then set, exactly:
  - video tracks: `first_sample_offset_ns = first_sample_rec_ns − (first in-file PTS)`;
  - audio tracks: `first_sample_offset_ns = first_sample_rec_ns`
    (the two differ because the audio reader ignores the in-file PTS origin and the video reader
    adds it; a host test must prove sync, see M2);
  - segment `s0`: `start_rec_ns = 0`, `end_rec_ns =` the main track's probed duration,
    `start_reason: record_start`, `end_reason: record_stop`;
  - `recording.start_host_ns = t0`, `stop_host_ns = t0 + duration`, `pauses = []`;
  - `edl = sc_core::edit::edl_between_pauses(duration, &[])`; state `finalized`.
- `add_tracks(dir, spec, decoder)`. Same per-track input as `finish`. Appends the tracks, the
  camera overlay and the mix entries, then saves atomically. Preconditions: state `finalized` or
  `recovered`, exactly one segment, no existing `camera` track, no editor session open. A second
  microphone track gets the id `mic-2`. There is no undo (tracks are outside the edit document);
  the UI confirms first.
- `discard(dir)`. Deletes a take the user threw away.

**Fixed values for every phone track:** `container: "mov_fragmented"`; `codec: "hevc"` (video) or
`"aac"` (audio); `fragment_interval_s: 1.0`; `VideoInfo` variable frame rate true, keyframe
interval 1.0 s, BT.709 limited range; `ScreenSettings.resolution: native`, `cursor: false`,
`click_highlight: false`; `system_audio: off`; `output` left at the `new_recording` defaults.

| Case | Tracks (id → file, kind) | Segment `s0` source and `via` | Overlay and mix |
|---|---|---|---|
| Two cameras | `screen-000` → `tracks/screen-000.mov` (`screen`, the back camera); `camera` → `tracks/camera.mov` (`camera`, the front camera); `mic` → `tracks/mic.mov` (`mic`) | `Camera { device_id: <AVCaptureDevice.uniqueID>, device_name }`, `own_chooser` | Overlay `cam0` on `camera` with one `CameraKey::default_placement()` key, mirrored. Mix entry for `mic` at 0 dB. |
| One camera | As above without `camera` | Same | `overlays: []` |
| Imported screen recording | `screen-000` (re-encoded video); `device_audio` → `tracks/device_audio.mov` (`device_audio`) when the clip has sound | `Display { display_id: "ios:screen-recording", display_name: "iPhone screen recording", scale: 1.0, frame_pt: None }`, `system_picker` | Mix entry for `device_audio`. `recording.extra["ios"] = {"origin":"import","kind":"screen_recording"}` |
| Imported video | Same as the row above | `Camera { device_id: "ios:import", device_name: "Imported video" }`, `system_picker` | Same, with `"kind":"video"` |
| Added later | `camera` and `mic` (or `mic-2`) appended | Unchanged | Overlay `cam0` and mix entry appended |

### G.2 The Rust/Swift boundary (`sc_mobile`, UniFFI proc-macros)

```text
uniffi::setup_scaffolding!();
enum   ScError { Message { text: String } }
record EngineConfig { projects_dir, data_dir, fonts_dir, tmp_dir, app_version: String }
#[uniffi::export(with_foreign)]
trait  EngineEvents: Send + Sync { fn on_event(name: String, json: String); }

object Engine
  new(cfg, events) -> Result<Arc<Engine>>
      // creates dirs, sc_text::fonts::set_resource_fonts_dir(fonts_dir), removes stale .lock
      // files, runs sc_record::recovery::scan
  app(action, args_json) -> Result<String>
      // library, library_item, library_rename, library_trash, poster, fonts,
      // export_options, export_preset_save, export_preset_delete, debug_make_demo (debug only)
  recording_begin(spec_json) -> Result<String>
  recording_finish(dir, result_json) -> Result<String>
  recording_discard(dir) -> Result<()>
  add_tracks(dir, spec_json) -> Result<String>
  open_editor(dir) -> Result<Arc<EditorSession>>
  set_active(active: bool)
  memory_warning()

object EditorSession
  call(action, args_json) -> Result<String>
      // state, edit, undo, redo, seal, copy, cut, paste, play, pause, silences, rename,
      // background_image, export_estimate, captions_status, captions_audio, captions_apply,
      // captions_remove
  seek(tl_ns: i64)
  attach_layer(layer: u64, width_px: u32, height_px: u32) -> Result<()>
  resize(width_px: u32, height_px: u32)
  detach_layer()          // synchronous: the surface is dropped before it returns
  audio_reset()           // rebuilds the cpal Playback
  start_export(settings_json, out_path) -> Result<Arc<ExportRun>>
  close() -> Result<()>

object ExportRun
  info() -> ExportInfo { kind: Video|Gif, width, height, fps: u32, frames: u64, has_audio: bool,
                         sample_rate: 48000, channels: 2, video_codec: String, bitrate: u64 }
  next_video() -> Result<Option<VideoFrame { index: u64, nv12: Vec<u8> }>>
  next_audio(max_frames: u32) -> Result<Option<AudioBlock { first_frame: u64, pcm_f32le: Vec<u8> }>>
  next_gif()   -> Result<Option<GifFrame { index: u64, delay_ms: u32, rgba: Vec<u8> }>>
  restart()   cancel()   finish(error: Option<String>)
```

- **Actions and JSON shapes are the desktop's.** `EditorSession.call` is the desktop
  `Core::editor` dispatcher (`engine/app/src/editor.rs`); `edit` takes an `EditOp` in the serde
  shape defined in `engine/crates/core/src/edit.rs` (`{"op":"split","at_tl_ns":…}`).
- **Events** use the desktop names and payloads: `editor-doc`, `editor-playhead`, `editor-frame`,
  `editor-media`, `export-state`, `export-progress`, `library-changed`, plus `engine-log`.
- **Metal layer.** A `UIView` subclass whose `layerClass` is `CAMetalLayer`, wrapped in
  `UIViewRepresentable`. On the main thread Swift sets `contentsScale` and `drawableSize`, then
  calls `attach_layer` (first time) or `resize`. The pointer is
  `UInt64(UInt(bitPattern: Unmanaged.passUnretained(layer).toOpaque()))`. Rust creates the surface
  on its render thread through `Compositor::metal_layer_surface`. Swift keeps the layer alive
  until `detach_layer` returns.
- **Export runner (`export_run.rs`).** Accept only MP4 and MOV with H.264 or HEVC plus AAC, and
  GIF; reject every other format before calling `plan()`. Video:
  `FrameRenderer::new(…, OutputFormat::I420Bt709Limited)`, interleaved to NV12 in Rust. Audio:
  `TimelineAudio::new(…, 48000)` read in 4,800-frame blocks up to `mix_samples(fps, frames)`.
  Rust emits `export-state` and `export-progress` in the `dto.rs` shapes. Swift copies rows into
  `420v` pixel buffers from the writer's pool, tags BT.709 primaries, transfer function and
  matrix, and stamps frame `index` as `CMTime(value: index, timescale: fps)`. GIF: `Rgba8` frames
  into ImageIO.
- **Export formats offered on the phone:** MP4 (H.264, HEVC), MOV (H.264, HEVC), GIF. Sizes and
  frame rates come from `sc_export::plan` exactly as on the Mac.

### G.3 Recording timing contract (Swift)

- One `RecordingClock` per take. `t0` is the host-clock presentation time of the first accepted
  main-video frame.
- For a sample with host time `h`: `rec = h − t0 − paused_before(h)`. Drop the sample if
  `rec < 0` or if it falls inside a pause. An audio buffer is kept only when it lies wholly
  outside every pause.
- Every writer calls `startSession(atSourceTime: .zero)` and appends each sample with its file
  timestamp set to `rec`. Pauses therefore leave no gap in the files and the project records
  `pauses: []`.
- Never use arrival time, `Date()` or a per-writer start time.
- Pixels are upright when written: set `videoRotationAngle` on the capture connection (and apply
  the transform during import re-encode). The engine's reader ignores `preferredTransform`.
- Force an 8-bit `420v` capture format with HDR off and BT.709. Tone-map HDR imports to SDR
  during the re-encode.
- Add yourself afterward: start the clip with
  `AVPlayer.setRate(1, time: .zero, atHostTime: T)` and use `t0 = T`, so `rec = h − T` exactly.

### G.4 Swift mirrors of Rust JSON, and the tests that keep them honest

- Swift mirror types are `Codable` structs ported one-to-one from the TypeScript mirrors in
  `engine/ui/src/lib/{editor,text,types,exporting}.ts`. Every `*_ns` field is `Int64`. Never
  `Double` for a time.
- Swift never writes `project.json` and never re-serializes a whole document. It sends `EditOp`s
  and specs; Rust owns the files.
- **Decode fixtures.** For every event payload and every action result, a Rust test in
  `rust/sc-mobile/tests/` writes a real example to `tests/fixtures/<name>.json`. A Swift test
  decodes every fixture file; an undecodable fixture fails the build.
- **Round-trip fixtures.** For every type Swift sends back inside an op (`TextItem`, `Redaction`,
  `Canvas` and its `Background` variants, `CameraKey`, `SegmentFraming`, `Speed`, `ExportSettings`,
  the recording and add-tracks specs), a Rust test builds a value with **every field set to a
  non-default value**, using a full struct literal with no `..Default::default()`, and writes it
  as a fixture. Because the literal is exhaustive, an engine bump that adds a field stops
  compiling until the fixture and the Swift mirror are updated. The Swift test decodes the
  fixture, encodes it again, and compares the two JSON trees (key order ignored, `1` equal to
  `1.0`). A missing or misspelled Swift field fails this test.
- Keys this plan stores in `extra` (`caption` on a text item, `captions` on the output,
  `ios` on the recording, `imported_from` at the top level) are declared in the Swift mirrors as
  explicit optional fields so they survive the round trip.

### G.5 Device link protocol, version 1

**Roles.** The phone runs an `NWListener` and advertises `_simplecapture._tcp` only while the app
is in the foreground and "Copy to Mac" is on. The Mac runs an `NWBrowser` and one `NWConnection`,
only while the Library's copy sheet is open or a pull is running. `includePeerToPeer = true` on
both. Over a USB cable this is expected to work but is not promised.

**Security.** TLS 1.2 only, cipher `TLS_PSK_WITH_AES_128_GCM_SHA256`, set up as in Apple's
"Building a custom peer-to-peer protocol" sample (`sec_protocol_options_add_pre_shared_key`,
minimum and maximum protocol version TLS 1.2, one cipher suite appended). Normal mode: PSK
identity `sc-link-1`, key = the phone's 32-byte link key. Pairing mode: identity `sc-pair-1`,
key = the QR secret. The phone runs one listener at a time and serves one connection; a second
gets `error busy`. There is no forward secrecy; the ADR says so.

**Keys.** The phone creates one random 32-byte link key (CryptoKit `SymmetricKey`), stored in the
Keychain with `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`, not synchronizable. "Forget all
Macs" replaces it. The Mac stores `{device_id, device_name, model, key}` per phone in
`<app data dir>/link/peers.json`, mode 0600, read and written only by `sc-companion`. Keys, the QR
secret and `peers.json` contents never pass through Rust, the web UI or any log.

**Pairing.**

1. The Mac helper makes a random 32-byte secret, valid for 120 seconds and one use, and shows it
   as a QR code. QR text:
   `SCPAIR1.<base64url secret>.<mac_id, 8 hex>.<base64url UTF-8 Mac name>`. The helper builds the
   QR with CoreImage `CIQRCodeGenerator` and hands the UI only the module matrix.
2. The phone scans it (VisionKit `DataScannerViewController`), then starts its listener in
   pairing mode with TXT `pair=1`.
3. The Mac tries each service advertising `pair=1` (at most 8, 5 s handshake timeout each); only
   the phone that scanned the code can complete the handshake.
4. Inside that session: `hello` / `hello_ok`, then `pair{mac_id,mac_name}` →
   `pair_ok{device_id,device_name,model,key}` (key base64, 32 bytes). The Mac saves the peer and
   sends `pair_done`. The phone records the Mac's name and restarts its listener in normal mode.

**Discovery.** Service `_simplecapture._tcp`, domain `local.`, any port. TXT: `v=1`,
`id=<first 8 hex of device_id>`, and `pair=1` only in pairing mode. The Mac picks the key for a
service by its `id`.

**Framing.** Each frame is a 5-byte header (`type` u8, `length` u32 big-endian) and a payload.
Read exactly 5 bytes, then exactly `length` bytes. Type `0x01` is one UTF-8 JSON object with a
string field `t`, at most 1 MiB. Type `0x02` is file data, at most `max_chunk` bytes. Any other
type: send `error unknown_type` and close. Requests carry an integer `id`; replies carry `re` with
the same number. Exactly one request is in flight at a time. Unknown JSON keys are ignored. An
unknown `t` gets `error unknown_type` and the connection stays open.

| Request | Reply |
|---|---|
| `hello{proto:[1],role:"mac",app}` | `hello_ok{proto:1,device_id,device_name,model,app,max_chunk:262144,features:[]}`, or `error version_unsupported{min,max}` and close |
| `list{}` | `list_ok{projects:[{id,name,title,created_at,duration_ns,bytes,rev,state,poster}]}`; `state` is `ready`, `recording` or `busy`; `rev` is null until hashed; `poster` is `{bytes,sha256}` or null |
| `manifest{project}` | `manifest_ok{project,rev,total_bytes,files:[{path,bytes,sha256}]}` |
| `get{project,rev,path,offset}` | `get_ok{bytes,offset}`, then data frames totalling `bytes − offset`, then `get_end{sha256}` (of the whole file) |
| `done{project,rev}` | `done_ok{}`; the phone marks the project "On your Mac". It never deletes. |
| `ping{}` | `pong{}` |

- Either side may send `bye{reason}` (`done`, `background`, `user`) and close. Cancel is closing
  the connection.
- `error{re?,code,message}` codes: `version_unsupported`, `bad_request`, `unknown_type`,
  `not_found`, `not_ready`, `changed`, `busy`, `io`, `too_large`, `canceled`, `internal`.
- Files sent: everything in the project folder except `.lock`, `thumbs/**` and any path with a
  segment that starts with a dot. Order: tracks first, `project.json` last. Paths are
  `/`-separated, NFC, relative, with no `..` and no empty segment; the Mac rejects anything else.
  The virtual path `@poster` returns a JPEG at most 480 px wide.
- `rev` is the lowercase hex SHA-256 of the lines `path\0bytes\0sha256\n`, sorted by path. The
  phone hashes files when a take is finalized and caches hashes by (path, size, modified time).
- Timeouts: `manifest` 300 s, everything else 30 s. The Mac sends `ping` every 10 s when idle.
- The phone keeps the screen awake while a Mac is connected.

**Landing on the Mac.**

1. Before pulling: `total_bytes × 1.1` must fit in free space.
2. Files go to `<Library>/.sc-incoming/<project id>.part/` (the Library listing skips it).
   `.part/.manifest.json` records the `rev` and which files are verified.
3. After each file the Mac hashes the complete file on disk and compares with `get_end.sha256`.
   Mismatch: delete the file, retry once from offset 0, then fail with `io`.
4. Retry with the same `rev`: skip verified files and resume the partial one at its current
   length. A different `rev` or a `changed` error: delete the `.part` folder and start again once.
5. After the last file, Rust `import::land` loads the project, checks every track file exists,
   and renames the folder into the Library. First import keeps the project `id` and adds a
   top-level `imported_from{device_id,project_id,rev}`. If the Library already has that `id` or
   `imported_from.project_id`: same `rev` shows "Already on this Mac"; a different `rev` offers
   "Copy again", which makes a new folder with a fresh `id`. Never overwrite, never merge.
6. On `bye{background}`: show "Paused: open simple-capture on your iPhone" and resume by itself
   when the service reappears, for up to 10 minutes. One pull at a time across all devices.

### G.6 `sc-companion` (Mac helper) stdio contract

`sc-companion link --state-dir D --cache-dir C` is long-lived, reads one JSON object per line on
stdin, writes one per line on stdout, and exits within one second of stdin closing. First event:
`{"ev":"ready","v":1}`.

- Commands: `browse_start`, `pair_begin{mac_name}`, `pair_cancel`, `list{device}`,
  `pull{device,project,dest}`, `cancel`, `forget{device}`.
- Events: `state{browse:"ready"|"denied"|"failed"}`, `devices{devices:[{id,name,model,online}]}`,
  `pair_qr{rows:["1011…"],expires_s}`, `paired{device}`, `pair_failed{code}`,
  `projects{device,projects,poster_dir}`, `progress{project,done_bytes,total_bytes,bps}` (at most
  4 per second), `pull_done{project,rev,dest}`, `pull_failed{code,message,resumable}`.
- Test hooks (environment): `SC_LINK_ENDPOINT=127.0.0.1:PORT` connects straight to an address
  with no Bonjour; `SC_LINK_KEY=<hex>` supplies the key. Automated tests always use these, over
  loopback, so they never trigger the Local Network prompt.

One-shot forms: `sc-companion transcribe --wav F --locale L --out J` (writes
`{"v":1,"locale":L,"words":[{"start_ns","end_ns","text"}]}`), `sc-companion locales`.

### G.7 Captions

- A caption is an ordinary `TextItem` with one extra top-level key,
  `"caption": {"v":1,"track":"mic","locale":"en-US","words":[[start_ns,end_ns,"text"],…]}`
  (word times relative to the item). The output carries
  `"captions": {"v":1,"track","locale","fingerprint"}`. No new `EditOp`.
- Generating replaces all caption items in **one undo step**: sequential `sc_core::edit::apply`
  calls and a single `History` commit. "Remove captions" deletes every item that has the key.
- Recognition runs **per track in recording time** on a 16 kHz mono 16-bit WAV of one track:
  `mic` if present, else `device_audio`, else `system_audio`. The transcript is cached in
  `thumbs/transcript-v1-<track>-<locale>.json`, so regenerating after edits needs no recognizer.
- Pure Rust in `engine/crates/core/src/captions.rs`, used by both apps:
  `to_timeline(words, doc, track)` maps recording-time words through the clips (cuts, speed,
  duplicates) the way `silence.rs` maps silences; `group(words, Limits{max_chars: 32,
  max_ns: 4 s, gap_ns: 600 ms})` also breaks after `.`, `?`, `!` once a group has three words,
  enforces a 300 ms minimum and never overlaps items; `fingerprint(doc)` hashes the clip layout.
- After later edits captions ripple like any text. Reordering clips does not move text, so the
  Captions panel compares the stored fingerprint with the current one and offers "Regenerate".
- Default look: a bottom-centre preset using the existing `words` in-animation.
- Recognizer: `SpeechAnalyzer` + `SpeechTranscriber` in `SCSpeech` (iOS 26 and macOS 26 or
  later). On older macOS the panel says "Captions need macOS 26 or later". The language model is
  downloaded by the OS from Apple only when the user presses "Download from Apple"; audio never
  leaves the device.
- Tests never use a microphone, a model or the network: `SC_CAPTIONS_FAKE=<transcript.json>`
  stands in for the recognizer.

### G.8 Optional iCloud (last milestone)

An **outbox**, not sync. When the user turns it on, the phone copies finished projects to
`Documents/Outbox/<project id>.sc` in the ubiquity container `iCloud.com.simplecapture.desktop`.
The Mac lists that folder, downloads on demand file by file (`startDownloadingUbiquitousItem`,
progress from `NSMetadataQuery`), copies into `.sc-incoming` under `NSFileCoordinator`, and lands
through the same `import::land`. Nothing is ever edited inside iCloud. The phone shows the outbox
size, removes an item once the Mac confirms or after 30 days, and on a quota error says "iCloud is
full; kept on this iPhone". On the Mac it ships in the App Store edition first (the DMG has no
provisioning profile); the same binary hides the feature when the ubiquity URL is nil.

## Part H. Verification

**Where each kind of thing is proven**

| Level | Runs on | Proves | Command |
|---|---|---|---|
| Rust host tests | the Mac, no simulator | project assembly, edit model, session actions, export runner, captions maths, JSON fixtures | iOS repo `just test-rust`; desktop `cargo test --locked --workspace` |
| Swift package tests | the Mac | link protocol codec, transport over loopback, pairing, speech with a fake recognizer | `swift test --package-path apple/SimpleCaptureKit` |
| Swift unit tests | simulator | mirrors (decode and round-trip fixtures), recording clock, writers, export writers, import transcoder | `just test-sim` |
| UI tests | simulator | each screen's flow on the synthetic source and the demo project; accessibility audit; background/foreground cycles | `just test-sim` |
| Screenshots | simulator | layout at several sizes, light and dark, largest text | `just sim-shot NAME …`, then read the PNG |
| Lab | a real device (owner) | GPU, decode speed, audio clock, two cameras, export speed | Lab screen at ★ gates |
| Manual script | real devices (owner) | everything a person has to judge | `docs/MANUAL_TEST.md` at ★ gates |
| Desktop regression | CI on three OSes, plus live tests under the dev host | the Mac app did not change behaviour | `just ci-local-fast`, GitHub CI, `just test-live …` |

**Screenshot review checklist** (the agent answers each in its report): nothing clipped or
overlapping; text readable at the largest size; controls at least 44 points; dark mode has no
black-on-black or white-on-white; safe areas respected; the layout still makes sense at the
narrowest and widest sizes.

**End-to-end proof for the whole project** (the last gate before release): record on the phone
with two cameras, edit (cut, text, blur, captions), export an MP4 to Photos, open the Mac app,
Copy from iPhone, open the pulled project, export it as WebM and GIF. Every step is in
`docs/MANUAL_TEST.md` of one repo or the other.

## Part I. Known traps

Each line is a mistake that has already been identified, with the rule that prevents it.

**Build and repos**
1. Running cargo from the wrong folder or without `--locked` builds Skia without FreeType and
   drifts the lock file. Rule: use `just`; never `cargo update`; never a global
   `RUSTFLAGS=-D warnings`.
2. A `[workspace]` manifest at the iOS repo root breaks Cargo. Rule: the only one is
   `rust/Cargo.toml`.
3. Editing files under `engine/`. Rule: never; `just check` fails if the submodule is dirty or
   its commit is not on desktop `main`.
4. Stale UniFFI output. Rule: bindings are regenerated on every `just rust` by the bindgen binary
   in the same workspace; never committed, never edited.
5. Hand-editing the Xcode project. Rule: `project.yml` and `just gen` only.
6. Adding a capability (iCloud, App Groups, Push, anything) to the iOS target. It changes the
   shared App ID and invalidates the Mac App Store profile CI uses. Rule: no entitlements file
   until M12, and then only as an owner step.
7. Changing the bundle ID to get past a signing error. Rule: never; signing problems go to the
   owner (M0.13).

**Project format and timing**
8. Adding an "ios" enum variant, container string or codec string to `sc_core`. Older Mac
   versions would hide the project. Rule: existing variants only; provenance goes in `extra`.
9. Relying on a clip's rotation flag. The engine's reader ignores `preferredTransform`. Rule:
   upright pixels at capture and at import.
10. HDR or 10-bit capture. Rule: force 8-bit `420v`, HDR off, BT.709; tone-map imports.
11. Timestamps from arrival time, `Date()` or per-writer starts. Rule: one `RecordingClock`; file
    time equals recording time; every writer starts at zero.
12. Using the same start-offset formula for audio and video tracks. Rule: the two formulas in
    G.1, guarded by the M2.1 sync test.
13. Swift writing `project.json` or re-serializing a document. Rule: only Rust writes; Swift
    sends ops and specs.
14. Swift mirrors drifting from Rust (a forgotten field silently resets a value). Rule: the
    round-trip fixtures of G.4; `*_ns` fields are `Int64`.
15. Stale `.lock` files after a crash make projects look busy. Rule: `Engine.new` clears locks
    before the recovery scan.

**Rust/Swift boundary and lifecycle**
16. GPU work while the app is in the background gets the app killed or hangs a readback. Rule:
    `set_active(false)` returns before the scene finishes resigning active; no export pulls while
    inactive.
17. Calling the engine from inside an event callback, or from many threads. Rule: callbacks only
    hop to the main actor; calls go through the one `EngineClient` actor.
18. A dead audio stream after an interruption freezes the playhead. Rule: `audio_reset()` on
    interruption end, route change and foreground; only Swift touches `AVAudioSession`.
19. Calling process-spawning export code on iOS. Rule: from `sc_export` import only `plan`,
    `settings`, `recipe` and `audio::mix_samples`.
20. Default MainActor isolation leaking onto generated FFI code or per-frame capture code. Rule:
    generated code lives in the `EngineFFI` module; capture and export classes use their own
    queues.

**Desktop repo**
21. Editing the dev host app to get Local Network or Speech permission. Rule: never touch
    `tools/macos-dev-host/`; automated tests use loopback and fake transcripts.
22. Using Bonjour in automated tests (triggers the Local Network prompt). Rule: `NWBrowser`
    appears only in `LinkBrowser.swift`, never under `Tests/`.
23. Adding `std::net`, a Rust networking crate, `URLSession` or an `http` URL "just for the
    link". Rule: Rust never opens sockets; `netcheck.sh` forbids the rest.
24. Adding a remote Swift package. Rule: `Package.swift` has no `.package(url:`.
25. Giving the helper its own Info.plist or bundle. Rule: it is a bare executable in
    `Contents/MacOS`; usage strings live only in `app/macos/Info.bundle.plist`.
26. Relaxing the LGPL check for all helpers. Rule: the exemption names `sc-companion` only.
27. Adding `network.server` or editing entitlements for the link. Rule: the Mac is a client;
    entitlements are frozen until D9.
28. `cfg!(target_os)` in `build.rs`, or forgetting stubs for Windows and Linux. Rule: every new
    action compiles everywhere and returns `{"available": false}` off the Mac.
29. Starting the helper at app launch (an unprompted Local Network alert). Rule: spawn on
    `link_open` only.
30. Landing files straight into a `.sc` folder, or overwriting a project with the same id. Rule:
    write under `.sc-incoming/*.part`, rename after `land` validates, never overwrite.
31. Sending keys or the QR secret through Rust, the UI or logs. Rule: only the helper reads
    `peers.json`; never log a key.
32. Using the timeline mix for captions, or downloading the speech model automatically. Rule:
    one track in recording time; download only from the explicit button.

**Store**
33. The shared listing's subtitle says "Screen Recorder & Editor" and applies to the iPhone
    listing too. Rule: store text for iOS never claims in-app screen recording; the owner
    changes the shared subtitle before the first iOS submission (A.3).
34. Uploading a build or changing App Store Connect from a session. Rule: owner only.

## Part J. Platform facts this plan relies on

Checked on 2026-12-01. "Observed" means developers report it and Apple does not document it; the
plan treats those as things to prove at a gate, not as promises.

**This Mac today:** macOS 26.7.3 on Apple silicon; Xcode 27.2 (Swift 6.4, iOS SDK 27.2) in
`/Applications/Xcode.app`, but `xcode-select` points at the Command Line Tools; no simulator
runtime installed; no iPhone or iPad paired; the only signing identity is Developer ID Application
(no Apple Development identity yet); Rust 1.100.0 without the iOS targets; XcodeGen and UniFFI
tooling not installed; `swift-format` 6.4 ships inside Xcode; Homebrew has XcodeGen 2.49.0.

| Area | Fact | Source |
|---|---|---|
| Store uploads | App Store uploads must be built with the iOS 26 SDK or later now, and with the iOS 27 SDK (Xcode 27) from April 2027. Xcode 27.2 on this Mac satisfies both. | Apple "Upcoming requirements" news |
| Shared listing | iOS and macOS apps in one App Store record must use the same bundle ID. Each platform has its own versions, builds, description, keywords and screenshots. **Name and subtitle are shared across platforms.** | [Universal purchase](https://developer.apple.com/support/universal-purchase/), [App information reference](https://developer.apple.com/help/app-store-connect/reference/app-information/required-localizable-and-editable-properties) |
| Bundle ID | Whether an App ID that was registered through the API as `MAC_OS` can sign an iOS build without changes is unconfirmed. Gate at M0. | [forum](https://developer.apple.com/forums/thread/751188) |
| Two cameras | `AVCaptureMultiCamSession` records front and back at once on supported devices; check `isMultiCamSupported`, keep `hardwareCost` at or under 1.0, and fall back to one camera. | [AVCaptureMultiCamSession](https://developer.apple.com/documentation/avfoundation/avcapturemulticamsession) |
| Screen recordings | iOS's built-in recorder saves ordinary videos to Photos; PhotoKit marks them with the `videoScreenRecording` subtype. | [forum](https://developer.apple.com/forums/thread/734911) |
| Broadcast extension | A ReplayKit broadcast upload extension has a hard memory cap of about 50 MB and is killed when it goes over (observed, widely reported). | [forum](https://developer.apple.com/forums/thread/651367), [forum](https://developer.apple.com/forums/thread/689128) |
| GPU in background | iOS does not allow GPU work once the app is in the background; command buffers fail. All Metal/wgpu work must stop before the app is backgrounded. | [Preparing your Metal app to run in the background](https://developer.apple.com/documentation/metal/preparing-your-metal-app-to-run-in-the-background) |
| Background export | `BGContinuedProcessingTask` (iOS 26) is best-effort and gives no background GPU on iPhone, so export runs in the foreground and pauses when the app leaves it. | [BGContinuedProcessingTask](https://developer.apple.com/documentation/backgroundtasks/bgcontinuedprocessingtask), [forum](https://developer.apple.com/forums/thread/816774) |
| Rust in the app | UniFFI generates Swift bindings from Rust proc-macros; the static libraries are packaged as an xcframework. | [UniFFI: integrating with Xcode](https://mozilla.github.io/uniffi-rs/latest/swift/xcode.html) |
| GPU surface | wgpu presents to a `CAMetalLayer` through `create_surface_unsafe(SurfaceTargetUnsafe::CoreAnimationLayer(ptr))`; the desktop render crate already does this on macOS. | [wgpu-in-app](https://github.com/jinleili/wgpu-in-app) |
| Skia | `skia-binaries` 0.157.0 publishes prebuilt iOS archives, but this project forces a source build with FreeType options, so the iOS build compiles Skia from source too. | [skia-binaries](https://github.com/rust-skia/skia-binaries) |
| Xcode project | XcodeGen builds the `.xcodeproj` from `project.yml`. | [XcodeGen project spec](https://github.com/yonaskolb/XcodeGen/blob/master/Docs/ProjectSpec.md) |
| Mac reading the phone | There is no public API for a Mac app to read an iOS app's files over USB. The private `usbmuxd` route needs a sandbox exception App Review rejects. | [forum](https://developer.apple.com/forums/thread/658393) |
| Local link | Network.framework with Bonjour connects a Mac app and an iPhone app on the same Wi-Fi and over peer-to-peer Wi-Fi (`includePeerToPeer`). It is reported to work over a plain USB cable too (observed). | [NWBrowser](https://developer.apple.com/documentation/network/nwbrowser), [WWDC19 713](https://developer.apple.com/videos/play/wwdc19/713/) |
| Link security | TLS with a pre-shared key is TLS 1.2 only on Apple platforms, and a short human-typed code can be brute-forced offline from a captured handshake. The plan uses a random 32-byte key carried by a QR code, never a typed code. | [forum](https://developer.apple.com/forums/thread/745186) |
| Local network privacy | On iOS, and on macOS 15 and later, the app needs `NSLocalNetworkUsageDescription` and `NSBonjourServices`; the user is asked once. Helper processes can break the attribution to the app. | [TN3179](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy) |
| Phone must be open | iOS suspends background apps, so the phone app has to be on screen while the Mac pulls from it. | TN3179, iOS app lifecycle |
| Captions | `SpeechAnalyzer` with `SpeechTranscriber` (iOS 26, macOS 26) transcribes on the device, gives time ranges with `attributeOptions: [.audioTimeRange]`, and installs language models through `AssetInventory`. Swift-only API. `SFSpeechRecognizer` covers macOS 14 and 15. | [SpeechAnalyzer](https://developer.apple.com/documentation/speech/speechanalyzer), [WWDC25 277](https://developer.apple.com/videos/play/wwdc2025/277/) |
| iCloud | iCloud Documents works for Developer ID apps only with a provisioning profile. Turning the capability on for an App ID invalidates that App ID's existing profiles, so the Mac App Store profile CI uses must be regenerated. Download per file with `startDownloadingUbiquitousItem`; folders are unreliable. | [Supported capabilities (macOS)](https://developer.apple.com/help/account/reference/supported-capabilities-macos), [startDownloadingUbiquitousItem](https://developer.apple.com/documentation/foundation/filemanager/startdownloadingubiquitousitem(at:)), [forum](https://developer.apple.com/forums/thread/709721) |
| Swift in the Mac app | `swift-rs` links a SwiftPM static library into a Rust binary from `build.rs`. | [swift-rs build.rs](https://docs.rs/swift-rs/1.0.7/src/swift_rs/build.rs.html) |
| Foldable iPhone | iPhone Duo has an outer and an inner screen; apps must lay out for any size and must not set `UIRequiresFullScreen`. | Apple iOS 27 developer notes |

## Part K. Out of scope

Do not build any of these, and do not leave hooks for them beyond what a task asks for:

- An in-app screen recorder (ReplayKit broadcast extension). Reconsider only after version 1
  ships, starting with a memory soak test on a real device; the owner decides.
- Direct sharing to TikTok, Instagram, YouTube or any other service. The system share sheet is not
  wired to exports either: exports go to Photos or Files.
- Captions on Windows and Linux.
- Sending Mac projects to the phone, two-way sync, editing a project in place inside iCloud, or
  any conflict resolution. Projects move one way: phone to Mac, as copies.
- WebM, AV1, ProRes, animated WebP or APNG export on the device (the Mac does those).
- HDR or 10-bit projects. Imported HDR clips are converted to 8-bit SDR Rec.709.
- External or USB cameras, Apple Pencil features, Stage Manager external-display features.
- Mac Catalyst, visionOS, watchOS, widgets, Live Activities, Shortcuts, Siri.
- Accounts, sign-in, analytics, ads, in-app purchases, subscriptions.
- Languages other than English for the app's own text.
- Android.
