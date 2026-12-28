# Decisions

Architecture decision records for Simple Capture. docs/SPEC.md stays the source of truth. When a
decision here changes the spec, the spec is updated only after the owner says OK.

**Status values**
- **Accepted**: the owner or the spec already decided this, and M0 evidence supports it.
- **Proposed — needs owner OK**: new, or changed from the spec's defaults. Not final until the owner
  approves it.
- **Conditional**: the owner approved it only if a stated condition holds; the entry says whether it does.
- **Superseded**: replaced by a later entry.

**Source keys** used below
- Research notes: [cap-recording], [cap-render-decode], [cap-editor-export], [cap-mit-crates],
  [kap], [ecosystem] = `docs/research/<key>.md`.
- Spikes: [S1] `spikes/01-helpers/`, [S2] `spikes/02-preview-transport/`,
  [S3] `spikes/03-macos-pipeline/`, [S4] `spikes/04-skia-text/`. Each has a `REPORT.md`
  (saved by the orchestrator from the consistency pass's drafts). The verifiers' own corrected
  numbers were never saved, so every spike number here was re-read from these saved files in the
  2026-11-19 consistency pass:
  - [S1] the three verification runs `results/run-20261119T214043Z`, `...T214312Z` and `...T214545Z`
    (the last is mirrored in `results/latest.md`); figures are their medians. All saved runs use a
    10 s clip; 30 s figures and the VideoToolbox size probe were re-measured in the consistency pass
    (outputs not in the repo; numbers quoted in CODEC_MATRIX §2.2).
  - [S2] `results/verify-r1..r3` and `results/verify-con1..2`.
  - [S3] `out/bench-quiet`, `out/bench-quiet2` and `out/bench-quiet3` (`summary.json`, per-recording
    `analysis.json`). The recordings in `out/` are gitignored; the summaries, analyses, `project.json`
    files and run logs are not (STATUS §1).
  - [S4] `out/bench-quiet.md` (one run) and `out/*.png`, plus three `--no-png` re-runs in the
    consistency pass (numbers quoted in ADR-021).
- M1 (2026-11-19/20): **[M1:<package>]** is the report that package returned to the orchestrator
  (for example [M1:soak] = wp-soak-test, [M1:e2e] = wp-e2e-cli). The reports themselves are not in
  the repo; **docs/STATUS.md §2 is the in-repo record of every M1 number**, each with its source.
  Local result files named there (`target/soak/…`, `target/e2e/…`, `target/app-driver/…`) are
  gitignored and exist only on the build Mac; every recording was deleted after its numbers were
  taken. GitHub CI runs are cited by run id.

**Machine caveat for every number**: measured on an Apple M3 Pro (5P + 6E cores, 18 GB), macOS 26.7.2.
The target is a base M1 with 8 GB, and **nothing was measured on an M1**. The "constrained" proxies
(4 threads, E-cores only, CPU hogs) turned out to be noisy or not constraining (see each spike), so
they are not a substitute for an M1 run.

---

## ADR-001: App identifier `com.simplecapture.desktop`
- **Status:** Accepted (owner decided, 2026-11-19).
- **Context:** The spec asked for a reverse-DNS identifier "like com.simplecapture.desktop" and said
  not to end it in `.app`. Tauri warns about identifiers ending in `.app`, because that suffix
  clashes with the macOS bundle extension. macOS keys privacy grants (TCC) to the identifier and the
  signing identity.
- **Decision:** The shipped app uses `com.simplecapture.desktop` on every OS. It is used for the
  Tauri `identifier`, the macOS `CFBundleIdentifier`, the Linux single-instance D-Bus name and app
  data paths.
- **Alternatives:** `com.simplecapture.app` (rejected: ends in `.app`). A personal-domain prefix
  (rejected: the owner chose this one).
- **Consequences:** Changing it later resets every macOS permission grant for existing users and
  moves their settings folder, so treat it as permanent. To clear a stuck Screen Recording grant,
  run `tccutil reset ScreenCapture com.simplecapture.desktop` (documentation only; agents never run
  it).

## ADR-002: One permanent dev host app for macOS permissions; no per-spike app names
- **Status:** Accepted (owner decided 2026-11-19, spec Platform notes; re-confirmed by the owner:
  "stop giving the capture spike apps new names"). This **supersedes** the earlier
  `com.simplecapture.spike.<name>` convention: no new spike, test or bench identifiers.
- **Context:** Every new bundle ID, app name or re-signed bundle makes macOS ask for Screen
  Recording, Camera and Microphone again, and the owner has to approve each prompt by hand.
  Spike 3 originally built its own identity (`com.simplecapture.spike.macos-pipeline`, plus a
  separate camera `.app`), which caused repeated approvals [S3].
- **Decision:** Every dev, spike, test or bench binary that needs a privacy permission runs as a
  child of `~/Applications/Simple Capture Dev.app` (`com.simplecapture.dev`) through
  `tools/macos-dev-host/run.sh <binary> [args]`. That host is signed once and never rebuilt.
  No other `.app`, Info.plist or bundle ID is ever created to obtain a permission. The rules are in
  `CLAUDE.md`.
- **Evidence:**
  - [S3] after the change: three rebuilds of the spike binary, 0 new prompts. All 39 `project.json`
    files made after the change (`out/bench-*`) record `permission_host = com.simplecapture.dev`, and the binary has no embedded
    Info.plist.
  - [S2] keeps the config strings `com.simplecapture.spike.preview` / "Preview Transport Spike"
    from before the rule, unchanged. Its `bench.sh` release build (default feature
    `custom-protocol`) builds no bundle (`bundle.active = false`), embeds no Info.plist and requests
    no permission, so it never prompts. It was deliberately **not** renamed again. Caveats:
    `pnpm tauri dev` disables `custom-protocol`, and tauri-codegen then embeds an Info.plist with
    CFBundleName "Preview Transport Spike", a new app name, so spike 2 must never be run that way;
    so its `"tauri"` package script now refuses to run. Its window snapshot is off by default,
    and `SC_SNAPSHOT=1` runs it through the dev host (STATUS §1).
  - The M0 workflow's task text still mentioned the old convention; it is retired by this ADR.
- **Consequences:**
  - Running `install.sh --force` resets every grant; only the owner may ask for that.
  - Under the host, whole-app capture exclusion does not work (ADR-010).
  - The host may need a one-time "Documents folder" grant when a binary runs from inside
    `~/Documents` (see STATUS risks).
  - Grants held by the dev host do not carry over to the shipped app (ADR-003).

## ADR-003: Sign the shipped app with one stable Apple Development identity
- **Status:** Accepted (spec Platform notes); **unblocked 2026-11-24** (see the update below). Was blocked: on 2026-11-19 the owner said they won't create an Apple Development identity for now ("I may in the future, but no promises"). See "Update 2026-11-19" at the end of this ADR.
- **Context:** An ad-hoc signature ties TCC grants to the binary's hash, so every rebuild counts as a
  new app. A real signing identity ties grants to the identifier plus team, so they survive
  rebuilds [S3]. No signing identity exists on this machine yet.
- **Decision:** From M1 on, sign every `com.simplecapture.desktop` build, and each helper inside it,
  with one Apple Development identity from a free personal team. Use the hardened runtime with the
  camera and audio-input entitlements.
- **Consequences:**
  - The owner creates the identity in Xcode (see STATUS).
  - tauri-bundler signs sidecars with the app's identity and entitlements; there is no per-sidecar
    entitlements option [ecosystem]. Narrower helper entitlements would need a custom signing step.
    We accept this for v1; a custom per-helper signing step is optional later work, not a v1
    requirement (LICENSES §5 is aligned with this).
  - On macOS 15+, apps that capture without `SCContentSharingPicker` get a "bypass the private
    window picker" alert and a re-prompt about once a month. We researched this but have not
    observed it [ecosystem]. Onboarding must explain it. Whether to use the picker is decided in ADR-028
    (conditional).

- **Update 2026-11-19 (no signing identity):**
  - Development: run the real app's debug and release binaries as children of the Simple Capture
    Dev host (`tools/macos-dev-host/run.sh`), exactly like the spikes, so its grants apply and
    rebuilds never re-prompt. A `just run` target does this.
  - Release bundles stay ad-hoc signed. TCC keys an ad-hoc app on its code hash, so after every
    update the user approves Screen Recording, Camera and Microphone again. Onboarding explains
    this and links to System Settings.
  - Option for the owner (not done; it creates a signing identity, so it needs their go-ahead): a
    **self-signed code-signing certificate** made in Keychain Access gives a stable designated
    requirement without an Apple account, so the owner's own builds would keep their grants
    across updates. It does not satisfy Gatekeeper for other people's Macs.
  - The ADR-028 picker test and the whole-app exclusion re-test (ADR-010) assumed a signed app;
    they run under the dev host instead, which cannot show signed-app behaviour.

- **Update 2026-11-24 (unblocked):** the owner has a paid Developer Program membership and a
  **Developer ID Application** certificate (team K9LZ5QLRFQ). `scripts/macos-sign.sh` signs the
  helpers and then the app (hardened runtime, secure timestamps, no `--deep`), notarizes with
  `notarytool` and staples; locally through the `simple-capture` keychain profile, in the
  package workflow through an App Store Connect API key when the Apple secrets are set
  (docs/RELEASING.md). First run: the app and a DMG were both Accepted with no issues, and
  `spctl` reports "Notarized Developer ID". The self-signed "Simple Capture Local Signing"
  certificate remains only as a fallback.

## ADR-004: Keep Tauri v2; do not switch to GPUI
- **Status:** Accepted (the spec default, confirmed by [S2]).
- **Context:** The spec says to switch to GPUI if the preview spike misses ≥30 fps at 1080p.
- **Evidence [S2]:**
  - Every transport delivered 58.5–60.1 fps out of the 60 produced (target 30), including full
    1920×1080 frames through the webview.
  - The native-surface path ran at 60.1 fps using about 20% of one core in total.
  - A/B latency from producer to draw: p50 10–12 ms, p95 16–18 ms.
- **Decision:** Pin Tauri 2.12.x and its plugins on `^2` / `~2.N`, never the 3.0 alphas
  [ecosystem]. Keep the renderer UI-agnostic on its own wgpu device so presentation is the only part
  tied to Tauri [cap-render-decode].
- **Alternatives:** GPUI, as Cap did. Rejected for now: it has no stable crates.io release since
  0.2.2 (October 2025), Cap maintains a fork with about 12.7k lines of patches, and the first build
  takes 11 min / 6.4 GB [cap-render-decode, ecosystem].
- **Consequences:** Revisit only if the base-M1 run or the Linux WebKitGTK run fails (both untested).

## ADR-005: UI framework is Svelte 5 + TypeScript + Vite
- **Status:** Accepted (owner 2026-11-19: "Svelte 5. Sure.").
- **Evidence:** [S2] built its UI on Svelte 5.58, Vite 8 and TypeScript 6 with
  `@tauri-apps/api` 2.12 and had no framework-related problems. No React comparison was made.
- **Decision:** Use Svelte 5 (runes) for `ui/`, managed with pnpm.
- **Alternatives:** React. Equally viable. Svelte has a smaller runtime and less boilerplate, and the
  spike already proved it with Tauri.
- **Consequences:** Check npm licenses with `pnpm licenses list --prod --json` plus an allowlist
  script [ecosystem].

## ADR-006: macOS bindings use the objc2 family
- **Status:** Accepted (owner approved M0 on 2026-11-19 without objecting to this proposal).
- **Context:** The candidates were objc2-*, cidre (which Cap uses through a git fork), the
  `screencapturekit` crate, and vendoring Cap's MIT macOS crates.
- **Evidence:**
  - [S3] built screen, camera, mic and system-audio capture, AVAssetWriter, AVAssetReader and Metal
    interop on objc2 0.6 / objc2-* 0.3.2.
  - Tauri 2.12.7 uses the same versions [ecosystem].
  - wgpu-hal 30 takes objc2-metal texture types directly, so decoded frames pass into wgpu with no
    glue types [S3].
  - cidre's build script runs `xcodebuild` and fails on this machine without a first-launched Xcode
    [cap-mit-crates]. `screencapturekit` compiles a Swift bridge through `xcrun` [ecosystem].
- **Decision:** Use objc2 0.6 and objc2-* 0.3.x, at the versions Tauri uses, for ScreenCaptureKit,
  AVFoundation, CoreMedia, CoreVideo, IOSurface, Metal and AppKit. Write our own wrappers. Cap's
  `scap-screencapturekit` serves as a design reference only (ADR-022).
- **Consequences:**
  - Do not upgrade objc2 ahead of Tauri, or the crates get duplicated. The objc2 main branch has
    unreleased breaking changes.
  - objc2-app-kit's default features link CloudKit and CoreData into the binary [S3]. M1 should
    trim those features. No network code is called, but the shipped binary should not link them.

## ADR-007: Preview transport per OS
- **Status:** **Accepted for macOS** (owner 2026-11-20, choosing "Try native layer" to close the M2 Preview's CPU gap). Windows and Linux stay on webview frames until their native paths are proven on real hardware (owner 2026-11-19: "Yeah, but only if you can figure out ways to do this in Windows and Linux"). See the 2026-11-19 and 2026-11-20 updates below.
- **Evidence [S2]**, quiet medians:

  | path | fps (of 60) | total CPU (% of one core) | WebContent memory |
  |---|---|---|---|
  | C, native CAMetalLayer under a transparent webview, 1080 | 60.1 | 20% | 39 MB |
  | B, URI-protocol pull + WebGL2, 960×540 device px | 59.5 | 38% | — |
  | B, 1920×1080 | 58.8 | 47% | 342 MB |
  | A, push Channel + WebGL2, 1920×1080 | 59.1 | 57% | 346 MB |

  - HTML, even with `backdrop-filter`, composites over the Metal layer (checked by window snapshot).
  - 2D `putImageData` costs 1.5–1.7× more WebKit GPU-process CPU than WebGL2.
- **Decision:**
  - **macOS:** render the preview into a CAMetalLayer-backed NSView placed *under* a
    transparent-background WKWebView. The UI reports the preview rectangle and Rust keeps the view's
    frame in sync with it.
  - **Fallback on every OS:** "webview frames", meaning frames at the preview's on-screen
    *device-pixel* size, pulled through a custom URI protocol (latest frame wins) into WebGL2
    `texSubImage2D`.
  - Both sit behind one `PreviewSink` trait.
  - **Windows and Linux** start with webview frames. A native surface under HTML would need WebView2
    composition hosting (not exposed by wry) or a GtkOverlay.
- **Alternatives:** The push Channel (A). It works, but costs more at 1080, and its backpressure
  accounting needs care: a bug in it stalled the producer during the spike.
- **Consequences:**
  - Relies on wry setting the private `drawsBackground = NO` key when a background colour is set
    (wry 0.57.3, `src/wkwebview/mod.rs:413-416`).
  - Keeping the view in sync on resize, scroll and zoom is untested.
  - Photon (glass) latency was not measured for any path.
  - Reword Pitfall 14 from "never send full-resolution frames" to "send at the preview's
    device-pixel size": on a Retina display, a preview about 960 pt wide *is* 1920×1080 device
    pixels.
  - WebKitGTK must be benchmarked on real Linux hardware by the end of M1 (STATUS).
- **Update 2026-11-19 (M1 pre-work, spikes 5 and 6):**
  - **Windows** ([spike 5](../spikes/05-native-preview-windows/REPORT.md)): plausible, unproven.
    Three layouts (a non-topmost DirectComposition visual, a child HWND below, or the parent
    swapchain as in wry's `examples/wgpu.rs`) compile for `x86_64-pc-windows-msvc`, and a built-in
    pixel probe decides between them, but nothing has been composited on Windows. Microsoft's docs
    are ambiguous about whether the webview's child window clips the visual.
  - **Linux** ([spike 6](../spikes/06-native-preview-linux/REPORT.md), Docker, software rendering):
    Wayland `wl_subsurface` under a transparent window **passes**; X11 native child window
    **fails** (Xvfb, no compositor); a GtkOverlay + GtkGLArea under the webview passes on both, but
    only with WebKit's DMA-BUF renderer, with a CPU copy per frame, and the HTML vanishes when the
    common NVIDIA workaround variables are set. Webview frames (pull mode) rendered everywhere.
  - **Decision:** the owner's condition is not met yet, so native preview is **off on every OS**,
    and the editor (M3) ships on webview frames, which spike 2 measured at 58.8–60 fps on macOS.
    `PreviewSink` keeps a native implementation slot per OS. Native paths are switched on only
    after hardware runs (Windows 10/11 for spike 5's probe; GNOME/KDE Wayland and Xorg for spike 6)
    show Windows and at least Wayland working; X11 would then stay on webview frames.
  - Cost of the decision on macOS: about 47% vs 20% of one core at 1080 in spike 2.
- **Update 2026-11-20 (macOS native layer on, M2 Preview window):**
  - The owner lifted the condition for macOS. The Preview window draws into a `CAMetalLayer` in an
    NSView just below its WKWebView (`sc_capture_macos::preview`). The view covers the page:
    the content layout rectangle under a standard title bar (WebKit insets the page there), the
    webview's whole frame under an overlay title bar (the editor), so page coordinates are layer
    coordinates and the page's handles line up with what is drawn; it resizes with the window.
  - The stage renderer draws at the display's pixel size with `Compositor::present` (the same
    compositor passes, then a blit into the drawable; no readback, BT.709 values passed through as
    sRGB, layer colour space sRGB to match WebKit). The page learns only the frame size, through a
    pixel-less `sc://live/stage` frame (format 2), and turns its background transparent.
  - The window gets `backgroundColor` in `tauri.conf.json`, which makes wry clear
    `drawsBackground`. `SC_PREVIEW=webview`, or any failure to attach the layer, falls back to
    webview frames.
  - Measured (release, FaceTime HD at about 25 fps, same driver method as ADR-042): **about 18% of
    one core** for the app and its WebKit processes (18.1–18.4% in three runs), down from 29.5%;
    WebKit's share fell from 9.0% to 0.5%. Camera off: 4.3%. The rest is macOS's camera pipeline,
    Metal's own threads and wgpu's per-frame work; the plan's 15% is still missed by about 3 points.
  - Resizing: the window's `Resized`/`ScaleFactorChanged` events re-fit the view to the content
    layout rectangle (so full screen, with no title bar, is covered too) and update the layer's
    scale; the renderer redraws at the new size on its next wake (at most 30 ms later, or the next
    camera frame). Flow 12 resizes the window and checks that the drawable equals the page's
    viewport in pixels and that the page's camera outline is where the camera was drawn.
  - Later the same day: the renderer waits for the next camera frame instead of polling every
    8 ms, and snapshots reuse their capture filter for 3 s instead of enumerating every window and
    app each second; measured 16.5–17.8% (within the run-to-run noise of the figure above).
  - Not measured: photon latency.
  - Windows and Linux: unchanged, webview frames.

## ADR-008: Raw tracks are fragmented QuickTime files from AVAssetWriter
- **Status:** Accepted (within the spec: "fragmented MP4/MOV", HEVC screen, ~1 s keyframes; verified by [S3]). Amended 2026-11-19 by ADR-034: the screen track is a list of segment files, one per source.
- **Context:** Cap's macOS non-fragmented path loses the whole file on a crash, and Cap turns
  fragmentation off whenever the camera is active [cap-recording]. The spec requires that a
  recording is never lost.
- **Decision:**
  - One AVAssetWriter per source, writing `.mov` (`AVFileTypeQuickTimeMovie`) with
    `movieFragmentInterval = 1 s`, in every mode, including screen + camera.
  - Screen: VideoToolbox HEVC (`hvc1`), 420v input, tagged BT.709 limited range, keyframe interval
    1 s set with both the frame-count and the duration keys.
  - Camera: HEVC at the camera's native format, up to 1080p30.
  - Mic and system audio: AAC LC, 48 kHz, each in its own file.
  - No in-process FFmpeg on macOS.
- **Evidence [S3]:**
  - SIGKILL at 6 s: every file stays readable, with at most 0.86 s of media lost (screen 0.08–0.14 s,
    camera about 0.8 s, mic about 0.77 s). ffmpeg reports no decode errors.
  - AVAssetReader reads every packet of the killed `screen.mov` (97, 169 and 114 frames, matching
    ffprobe's packet counts).
  - Writer "not ready" drops (`encoder_not_ready_drops` in `summary.json`): screen, mic and system
    audio 0 in all three quiet runs; camera 0, 0 and **6** (`bench-quiet3`). Capture-side camera
    drops were 0 in all three. So the writer did fall behind once, briefly, on the camera track; the
    bounded queue and drop counter in ARCHITECTURE §4 exist for exactly this, and the M1 soak test
    must report these counters.
- **Alternatives:** Segment files with our own manifest (Cap's DASH approach) or Matroska. Not
  needed: fragmented MOV already recovers.
- **Consequences:**
  - An idle screen delivers no frames, so the gap between keyframes can grow to 2.8 s. That does not
    hurt seeking (there are no frames in between) or crash safety.
  - Fragment interval vs. overhead is still to tune. The M0 wording "at 1 s, loss stays under 1 s"
    is corrected by the M1 result below.
- **M1 result (2026-11-20):**
  - Live kill tests under the dev host [M1:kill-recovery-test]: 12 SIGKILLs (a plain 6 s
    recording with camera, mic and system audio, and kills after `switch_begin`,
    `segment_prepare` and `segment_open`, 3 runs each). All 12 recover and export after the
    empty-file rule (ADR-038). Loss per track with `fragment_interval_s = 1.0`: 14 of the 21
    per-track measurements in the passing run were 1.003–1.056 s; the first attempt's worst was
    1.076 s. A kill just before a fragment boundary loses the whole unwritten fragment plus encoder
    latency, so [S3]'s 0.86 s was a favourable phase, not a bound. The live tool fails above
    fragment interval + 250 ms and warns above 1 s; the synthetic CI test (`kill_synth`) stays
    strict at ≤ 1 s because `.sctrk` writes are unbuffered.
  - The SIGKILLed-writer unit test lost 0.53 s (screen) and 0.57 s (mic) [M1:mac-av].
  - A writer killed between `segment_open` and its first append leaves a 0-byte file; recovery now
    drops it as empty instead of marking the project damaged (ADR-038, recovery).
  - Writer not-ready counts in the 30-minute soak: 0 on every track [M1:soak].
  - **Owner question (STATUS §5):** shorten `fragment_interval_s` (about 0.5 s should meet ≤ 1 s;
    the file-overhead cost is not measured) or restate the target as "≤ fragment interval +
    encoder latency".

- **Update 2026-11-24 (owner, Q-a):** the measured loss of up to about 1.08 s with 1 s fragments
  is accepted; it must not grow. `sc-devtools killtest live` fails above 1.1 s, and a test keeps
  `fragment_interval_s` at 1 s or less.

## ADR-009: Frame-rate and resolution policy for recording
- **Status:** Accepted (owner approved M0 on 2026-11-19 without objecting to this proposal).
- **Evidence [S3]:** HEVC encoder throughput on the M3 Pro:
  - 7680×2160: 46.3 fps (1.54× realtime at 30 fps).
  - 5120×2880: 52.3 fps.
  - 3840×2160: 90.3 fps.
  - 1920×1080: 315 fps.

  A full-display capture at 60 fps requested delivered only 44.5 fps (0 encoder drops).

  H.264 has two different limits, from two different encode paths:
  - [S3] AVAssetWriter H.264 (hardware not required) **does** encode above 4096 px, but slowly and
    unstably: 7680×2160 at 25.8 / 19.6 / 31.8 fps and 5120×2880 at 18.5 / 24.3 / 36.6 fps across
    the three quiet runs, against 46 and 52 fps for HEVC.
  - [S1] FFmpeg's `h264_videotoolbox -allow_sw 0` (hardware required) cannot open a session when
    either dimension exceeds 4096 (probed at 4098×2160 up to 8192×4320 in the consistency pass).
    With `-allow_sw 1` it opens at 5120×2880 and 7680×2160.
  - Together these suggest that above 4096 px VideoToolbox serves H.264 from a software encoder,
    which would explain [S3]'s low, noisy speed. That is an inference: [S3] did not record which
    encoder it got.
- **Decision:**
  - Default: 30 fps at native resolution, HEVC.
  - Offer 60 fps only when the capability probe's real encode at the actual capture size shows at
    least about 1.3× headroom. Otherwise offer "60 fps at 1×" or suggest 30 fps.
  - Never use H.264 for raw tracks with either dimension above 4096 px. The reason is throughput
    and stability (above), plus the likely software fallback, not that the encoder refuses to open:
    through AVAssetWriter it does open.
- **Consequences:** The M1's media engine ceiling is unknown, so the probe decides on each machine.
  Running an M1 is a pre-M2 action.
- **M1 update (2026-11-20, M1 plan §10 item 11, the probe-size rule):**
  - Probe v1 runs at launch and measures HEVC at 60 fps for every connected display's native and
    1× pixel size (sizes from CoreGraphics, no permission). A source may record at 60 fps (native or
    1×) only if its display's probe reached at least 1.3 × 60 = 78 fps. Windows and regions are
    never larger than their display, so a switch never re-probes. A display connected later is
    probed on the next launch and is not offered 60 fps until then. Sustained drops raise
    `FramesDropping`.
  - Measured rates are rounded to 0.01 fps, so the cached `probe-v1.json` compares exactly with a
    fresh probe (serde_json had read a 17-digit value back 1 ULP off; merge fix 96fbc5d).
  - On the M3 Pro [M1:export]: native 3024×1964 encodes at 117.9 fps (60 fps allowed), 1×
    1512×982 at 386.8 fps. `h264_videotoolbox -allow_sw 0` opens at 3840×2160 and 4096×2160 and
    fails at 4098×2160, as in [S1].
  - Delivered rate with `--fps 60` [M1:e2e]: 52.3 / 51.6 fps at native 3024×1964 and 52.5 / 50.8
    fps at 1× (two runs, `target/e2e/report-20261119-232627.json`, `…232905.json`). SCK delivers
    only on change, so this is a delivery figure on a changing test screen, not an encoder limit.

## ADR-010: Capture details on macOS
- **Status:** Accepted (within the spec); the formerly Proposed parts accepted with the M0 approval on 2026-11-19.
- **Decision:**
  - **ScreenCaptureKit:** pixel format 420v, BT.709 matrix, `queueDepth` 6, cursor shown, and
    `excludesCurrentProcessAudio = true`. 420v was chosen over BGRA because the HEVC encoder takes
    it directly and it uses 12 bpp instead of 32. BGRA was not measured [S3].
  - **Own-UI exclusion:** use an `SCContentFilter` that lists our windows one by one, and refresh it
    whenever our windows change.
    - Excluding the whole app fails under the dev host, because the child process is listed under
      the host's bundle ID [S3].
    - Re-test whole-app exclusion in the signed app in M1.
    - Tauri's `contentProtected` does not hide windows on macOS [ecosystem].
  - **Microphone:** AVCaptureSession, not AVAudioEngine. Its buffers carry host-time timestamps [S3].
    The SCStream mic output needs macOS 15+, so it is optional [ecosystem].
  - **Camera:** AVCaptureSession, auto-picking up to 1080p30 420v. Continuity Camera is detected by
    name and its Desk View companion, not by device type [S3].
  - **Frame copy:** *Proposed — decide in M1.* Cap copies every SCK frame into its own pixel-buffer
    pool, because AVAssetWriter can hold buffers long enough to starve SCK [cap-recording]. [S3] did
    not copy and saw no starvation in 10 s runs. A 30-minute soak test decides this.
- **M1 result (2026-11-20):**
  - **Frame copy: decided, no copy.** The 30-minute soak [M1:soak]
    (`target/soak/20261120-000343/summary.md`): display 3024×1964 at 2×, 30 fps, camera + mic +
    system audio All, switching display ↔ window every 5 min (6 segments). Screen 52,581 frames,
    0 dropped (0.000 %), writer not ready 0, longest stall 0.0 s, lowest 10 s rate 28.1 fps;
    0 StreamStopped, 0 source lost; RSS 73.3 MB at 2 min and 47.9 MB at 30 min (peak 78.4 MB,
    growth −25.5 MB). Every M1 plan §1 item 6 threshold passed. One debug-build run on the M3 Pro;
    an M1 8 GB run is still missing.
  - **Own-UI exclusion as built (M1 plan §10 item 9):** every stream excludes our registered
    window IDs plus every window our process owns at start, fetched with
    `onScreenWindowsOnly = false`. `SCShareableContent.currentProcess` (14.4+) also lists redacted
    windows of other processes (Menubar, Wallpaper, StatusIndicator), so it is filtered by our pid
    [M1:mac-sck]. A window created hidden and given a window number by `configure` stays excluded
    when shown (9 of 9 frames); a window created after the start is visible until
    `update_exclusions`, which takes 82–105 ms [M1:mac-sck]. When a menu of ours begins tracking
    (`OwnWindowsChanged`), every stream's exclusions are refreshed on a background thread at 0, 120
    and 400 ms; each refresh takes 35–153 ms [M1:app-integration]. The tray's Switch Source item
    opens the excluded popover rather than a submenu; our status item is excluded, leaving a gap in
    the menu bar.
  - **Tray menu leak: owner question (STATUS §5).** With the refresh on the main thread, 9 of 9
    sampled frames showed the open tray menu. With the background refresh: 0 frames in two runs,
    1 frame (about 66 ms after the menu opened) in a third [M1:app-integration,
    `target/app-driver/20261119-230228/report.json`]. A menu window becomes excludable only after
    `NSMenuDidBeginTracking` plus a filter update, so 0–1 frame can leak. Options: accept it, or
    exclude the whole app (`SC_EXCLUSION=app`), which fails under the dev host [S3] and is
    re-tested by the owner in the release bundle (MANUAL_TEST B4).
  - **Update 2026-11-24 (owner: fix it):** while recording, the tray icon has no system menu; a
    click opens `traymenu`, a menu-like window created hidden at launch and so excluded before
    any recording starts (Stop, Pause/Resume, Switch Source…, Open Recorder, Quit). Flow 05
    finds it in 0 of 37 frames with no grace period. Outside recording the tray keeps its menu.
  - The floating bar and switch popover were absent from the compared frames
    [M1:app-integration]; the CLI's own test window (magenta) was absent from all 963 checked
    frames [M1:e2e].
  - "Only the captured app" audio: SCK groups app audio by bundle ID, and every unbundled process
    lands in one group. With two unbundled tone apps the 440-vs-660 Hz isolation did not hold in
    the wp-mac-sck live test (both tones about 0.053), while a bundled app (Finder) isolated to
    silence [M1:mac-sck]. The later e2e step 6 (SC-TONE-440 → SC-TONE-660W, App mode) measured
    the other tone at zero power in both spans [M1:e2e]. The two results disagree and the cause is
    not known; until it is, App mode is documented as reliable for bundled apps only.
  - Screen Recording preflight cannot tell "denied" from "never asked", so without a grant the
    status reads `not_determined` [M1:mac-sck].

## ADR-011: Clock and track alignment
- **Status:** Accepted (the spec's clock rule, verified on macOS); the formerly Proposed details (start gate) accepted with the M0 approval on 2026-11-19.
- **Evidence [S3]:**
  - All four macOS sources already timestamp in mach host time: SCStream within 6 µs, camera under
    1 µs, mic within 0.15–1.18 ms.
  - Screen PTS equals the display time.
  - The `startCapture` completion arrives about 240 ms *after* the first frame (spike agent's
    figure; not re-derived from saved fields).
  - Camera and mic first samples came 2.67–2.83 s before the recording start in the three quiet
    `main` runs, and 1.67–1.72 s before it in the kill runs (`out/bench-quiet*/*/project.json`,
    `tracks[].offset_from_start_s`). The screen's first frame came 0.10–0.15 s before it.
  - The only A/V offset measured was screen flash to system-audio onset: 39–58 ms.
- **Decision:**
  - Keep everything on one host clock per OS (mach, QPC, CLOCK_MONOTONIC), converted once at the
    source boundary.
  - *Proposed:* use a start gate. Warm up every source during the countdown, pick one shared start
    time, discard earlier samples, and release the last pre-start screen frame.
  - Store each track's measured first-sample offset in `project.json`. Never snap start times
    together (Cap snaps within about 21 ms, which hides real offsets [cap-recording]).
  - Derive audio timestamps from cumulative sample counts anchored at the first buffer.
  - At stop, re-append the last screen frame at the stop time. [S3] verified this: 10.03–10.15 s
    files for 10 s recordings.
- **Consequences:** Mic sync is unverified, because the spike's mic did not hear the test sounds.
  The flash/beep/clap sync test is an M1 deliverable. Any fixed system-audio latency compensation
  must come from that test.
- **M1 result (2026-11-20):**
  - The start gate is built as proposed (ADR-038, record): `start_timeout_ms` 5000; the router
    buffers up to 16 frames that arrive before the start is fixed and places the newest one with
    PTS < start at rec 0; s0 always starts at rec 0.
  - **Decision: no fixed system-audio compensation.** `just sync-test` (flash in a fixture window
    plus a 1 kHz beep, at the start, after each of two switches and at the end):
    - final 3 runs [M1:sync-test, second attempt, `target/sync/20261120-005228/`]: video →
      system audio median −10.2 ms over 30 events (min −41.1, max +8.5), 27 of 30 within ±33 ms;
      per run −26.4, −4.8 and −3.1 ms;
    - earlier sets [M1:sync-test, first attempt]: median −15.6 ms (28 of 30) and −6.8 ms
      (30 of 30).
    - Negative means system audio is earlier than the flash. The three events outside ±33 ms each
      had a slow stimulus (issue → video 38–49 ms), and `issue → system_audio` was stable within a
      run but moved between sessions (about +0.5 ms in one run, about +19.5 ms in every other),
      roughly one IO buffer. A constant offset fixes neither.
  - Soak [M1:soak]: the system audio − screen offset changed by −21.1 ms between the start and
    end flash bursts over 30 minutes (start +26.8 ms, end +5.6 ms), within one frame; count-based
    vs host-time drift 0.0 ms on mic and system audio.
  - **Mic and camera sync are still unmeasured.** The system output was muted (`osascript` read
    `output muted:true`; agents never change the volume), so the mic heard none of the beeps; the
    camera saw a dark, static scene (largest luma step 0.02 levels). One earlier low-confidence
    camera onset was about 108 ms after the issue. Owner step: unmute, light the room and rerun
    `SC_SYNC_RUNS=3 just sync-test`, plus the clap check (MANUAL_TEST C1). Sync across pauses is
    M7.

## ADR-012: Pause keeps capture running
- **Status:** Accepted (owner approved M0 on 2026-11-19 without objecting to this proposal).
- **Decision:** While paused, keep sessions and writers open and drop samples. Apply a running pause
  offset in our writer wrapper, and log pause intervals in host time in `project.json`. Handle the
  held-back last frame carefully, since Cap had a bug there [cap-recording].
- **Alternatives:** Stop and restart the pipeline into a new segment, as Cap's studio mode does.
  This is simpler and safer, but resume is slower and each pause creates more files. It stays the
  fallback if the M7 tests show problems.

## ADR-013: Export helpers are built from pinned sources
- **Status:** Accepted (spec Licensing). Owner decision 2026-11-19 on sub-point 3: "we need to build our own with networking disabled". Windows and Linux helpers (and the Linux LGPL libraries) are built by us from pinned sources with `--disable-network`; BtbN prebuilt binaries are not used. Sub-point 1 (Windows floor) is re-evaluated against our own build in M6. Sub-point 2 (zlib/PNG and an AV1 decoder) accepted with the M0 approval.
- **Decision:**
  - **macOS:** static FFmpeg 9.0.2 built by our own script `third_party/ffmpeg/build-macos.sh`,
    using markus-perl/ffmpeg-build-script as a reference (attributed in THIRD_PARTY.md).
    - Configured with `--enable-gpl`, no `--enable-nonfree`, no `--enable-version3`, giving
      GPL-2.0-or-later.
    - Also `--disable-autodetect --disable-network`, with the file and pipe protocols only, minimum
      macOS 14.0, and builds for arm64 and x86_64.
    - Includes x264 r3222, x265 4.3, SVT-AV1 4.3.0, libvpx 1.17.0, Opus 1.6.1, Ogg 1.3.6 and
      Vorbis 1.3.7, plus VideoToolbox and AudioToolbox.
    - Every tarball is SHA-256-pinned in `third_party/versions.toml` [S1].
  - **Windows and Linux:** pinned BtbN "gpl" builds, verified against both `checksums.sha256` and
    the per-asset digest. Pin month-end `autobuild-YYYY-MM-DD-HH-MM` tags, because daily tags are
    deleted after 14 days [ecosystem].
- **Evidence [S1]:**
  - `otool -L` shows only system libraries and frameworks.
  - All 29 outputs pass ffprobe validation in 3/3 runs.
  - arm64 sizes: ffmpeg 20.3 MB, ffprobe 20.1 MB.
- **Sub-points (decided 2026-11-19, see Status):**
  1. BtbN's stated Windows minimum is 10 22H2, but the spec says 10 2004+. Either raise the spec's
     Windows minimum or record it as a helper limitation [ecosystem].
  2. Enable system zlib (which restores the PNG decoder) or drop PNG from the decoder list. Also add
     an AV1 decoder so the helper can decode its own AV1 output for the probe.
  3. BtbN builds are general-purpose and probably keep FFmpeg's network protocols. That would put
     networking code into the shipped Windows and Linux helpers (and the Linux LGPL libraries),
     against the spec's "no networking code anywhere", even though the app never passes them a
     URL. Either build our own helpers with FFmpeg-Builds' scripts plus `--disable-network`, or
     record an explicit exception here (see docs/LICENSES.md, "Networking"). Not checked yet.
- **Consequences:** The FFmpeg GPG signature is unverified, because gpg is not installed. Whether to
  ship ffprobe (20 MB per architecture) is decided in M5.
- **Update 2026-11-24 (pins refreshed):** FFmpeg 9.1, SVT-AV1 4.3.1 (now from GitHub, the
  project's canonical home) and nv-codec-headers 11.1.5.4 (still the 11.1 line, so drivers 470+).
  The FFmpeg 9.1 tarball's GPG signature is verified, which closes the first consequence above.
  gifski builds `--locked` against `third_party/gifski/gifski-1.34.0.Cargo.lock`: the crate's own
  lockfile with crossbeam-epoch raised to 0.9.20 (RUSTSEC-2026-0204). Checksums and cross-checks
  are in `third_party/versions.toml`.
- **Update 2026-11-25 (ADR-058):** the shipped macOS helper is now LGPL-2.1-or-later: the same
  script and pins without `--enable-gpl`, x264 and x265 (`build-macos.sh`'s default, into
  `third_party/out/macos-<arch>`). `SC_FFMPEG_LICENSE=gpl` still builds the GPL variant above
  into `out/macos-<arch>-gpl` for local experiments; it is never shipped.

## ADR-014: gifski is a separate sidecar
- **Status:** Accepted (spec).
- **Decision:** gifski 1.34.0 CLI, built from the pinned crates.io source with `cargo --locked`.
  It reads Y4M on stdin, always with explicit colour tags. It is never linked into the app, and
  cargo-deny bans the `gifski` and `imagequant` crates in the app graph [S1, ecosystem].
- **Consequences:**
  - The binary is AGPL-3.0-or-later and includes GPL-3.0-or-later libimagequant.
  - The default `gifsicle` feature (needed for the spec's "lossy" setting) compiles a Rust port of
    gifsicle's lossy LZW code. Its upstream licensing needs review before M5 [S1 verification].
    Reviewed 2026-12-25: the feature stays on, under gifsicle's alternative license, and gifsicle's
    notices ship with gifski (docs/LICENSES.md §3.2).
  - gifski prints no progress, so progress comes from frames written to its stdin.
  - gifski x86_64 has not been built.
- **Update 2026-11-25 (ADR-058):** Windows and Linux only. No macOS build ships gifski; GIFs
  there use FFmpeg's palette mode.

## ADR-015: Export pipe protocol, colour tagging and cancel
- **Status:** Accepted (within the spec's export design; verified by [S1]), the VP8 colour handling
  is split out as ADR-029 (accepted).
- **Decision:**
  - **Video:** Y4M on stdin (raw NV12 is also supported) through a bounded 3-frame queue, so a slow
    helper applies backpressure.
  - **Audio:** mixed in Rust and written to a temporary WAV file.
  - **Recipes:** never use `-ss`, `-to`, `-r` or scaling, because the renderer applies the EDL, size
    and fps [kap].
  - **Colour:** tag BT.709 limited range *on the frames* (`setparams`) as well as with the output
    options. FFmpeg 9 leaves primaries and transfer as "unknown" without it.
    - VP8: see ADR-029 (Proposed).
    - The palette-GIF path needs a BT.709 input tag.
  - **Encoder flags:** always pass `-tag:v hvc1` for HEVC and `-movflags +faststart` for MP4. Pass
    `-allow_sw 0` for VideoToolbox, so Fast never silently falls back to software.
  - **Cancel:**
    - Write to `<name>.part` and rename on success.
    - On cancel or failure, send SIGTERM, wait 1.5 s, then SIGKILL, and delete the `.part` file.
    - Sweep stale `.part` files on launch.
    - Keep "canceled" and "failed" as separate states.
  - **Progress:** frames written divided by total frames, plus `-progress` key=value lines for the
    final flush and the end signal [kap].
- **Evidence [S1]:**
  - SIGTERM finalizes in 0.22–0.24 s; a hung helper is killed by escalation in 1.53–1.55 s.
  - If the parent is killed, the helper sees EOF and exits by itself in about 0.23 s.
  - No helper processes were left over.
  - A SIGTERMed gifski exits in about 5 ms. ffprobe counts 18–20 frames in its partial in all five
    saved runs (the table's "playable = true"), but the file is truncated: re-checked in the
    consistency pass, it has no GIF trailer byte and its last frame fails LZW decode. Partials are
    always deleted anyway.

## ADR-016: Default export quality tiers
- **Status:** Accepted (owner approved M0 on 2026-11-19 without objecting to this proposal). The Small and High tiers still need a visual check before M5.
- **Decision (Small / Balanced / High):**

  | Encoder | Small | Balanced | High |
  |---|---|---|---|
  | x264 medium (CRF) | 26 | 22 | 18 |
  | x265 medium (CRF) | 28 | 25 | 22 |
  | SVT-AV1 preset 8 (CRF) | 38 | 32 | 26 |
  | VP9 good, cpu-used 4, row-mt, b:v 0 (CRF) | 38 | 33 | 28 |
  | VideoToolbox (q) | 50 | 60 | 70 |
  | AAC (aac_at) | 128k | 160k | 256k |
  | Opus | 96k | 128k | 192k |
  | gifski quality | 60 | 80 | 90 |

  Hide AV1 "Fast", since there is no AV1 hardware encoder here.
- **Consequences:** The owner should review these on real screen recordings before M5.

## ADR-017: GIF encoder naming
- **Status:** Accepted (owner approved M0 on 2026-11-19 without objecting to this proposal).
- **Evidence [S1]:** At 960×540, 15 fps:
  - FFmpeg palette mode (BT.709-tagged): 14.2 fps median (12.8–16.3), about 1× realtime,
    single-threaded. (15.6 fps, quoted earlier, was the untagged demo job in one run.)
  - gifski: 40.9 fps at quality 90 and 57.2 fps at quality 70.

  Palette mode is *slower* than gifski.
- **Decision:** gifski stays the default. Present FFmpeg palette mode as "Palette (colours and
  dithering control)", not "Fast".
- **Update 2026-11-25 (ADR-058):** on macOS there is no gifski, so palette mode is the only GIF
  encoder there.

## ADR-018: Skia is built from source with FreeType on every OS
- **Status:** Accepted (owner approved M0 on 2026-11-19 without objecting to this proposal).
- **Evidence [S4]:**
  - The stock macOS skia-safe binaries use CoreText. CoreText refuses to load the CBDT emoji font
    (tofu) and loads COLRv1 but draws nothing (0 coloured pixels).
  - With FreeType and `FontMgr::custom_empty()`, both formats render.
- **Decision:**
  - Build skia-safe 0.157.0 (`textlayout`) with `FORCE_SKIA_BUILD=1` and
    `SKIA_GN_ARGS="skia_use_freetype=true skia_use_system_freetype2=false skia_enable_fontmgr_custom_empty=true"`.
  - Load every font through `TypefaceFontProvider`, with no default font manager and font fallback
    disabled.
  - Cache the build in CI, or host our own archive through `SKIA_BINARIES_URL`.
- **Consequences:**
  - Build time on the M3 Pro: the saved first build (`target/ft-build.log`, machine under load)
    took 7 min 55 s. A clean build in a fresh target folder in the consistency pass took 2 min 42 s
    wall (load average 3.4 at the start), of which the skia-bindings build script took 144 s;
    whether the Skia source download came from a cache was not checked. The earlier "2 min 54 s"
    had no saved log. Incremental builds take seconds.
  - `FORCE_SKIA_BUILD` is what forces the source build. `SKIA_GN_ARGS` alone is silently ignored
    when a prebuilt archive matches [S4 verification].
  - Windows (clang-cl, Python, Ninja) and Linux are untested. They are the first M1 CI risk.
  - FreeType's FTL licence needs a credit in About → Licenses.
- **M1 update (2026-11-20):**
  - skia-safe also enables `embed-freetype`: on Linux, libfontconfig1-dev pulls in
    libfreetype-dev and skia-bindings otherwise adds `-I/usr/include/freetype2`, which clashes with
    the vendored FreeType (merge fix ec7f762, from [M1:ci]). No crate added. On macOS the build
    script reports the feature as redundant [M1:text].
  - Linux: the Skia FreeType build passes in the local ubuntu:24.04 container (aarch64) and on the
    GitHub ubuntu-24.04 runner (full job green in run 44695891492) [M1:ci, M1:ci-green].
  - Windows: windows-2025 now ships VS 18, whose STL rejects the image's clang-cl 20 (STL1000), so
    a cold Skia build upgrades LLVM to 22.1.8 (only on a Skia cache miss) [M1:ci-green]. In run
    44710191597 (m1 @ 76426a6) the Windows Skia cache was **restored**, so the upgrade was skipped,
    yet the skia-bindings build script still ran a source build during clippy (the cached out dir
    evidently did not match this build's hash) and clang-cl 20 failed with STL1000. So the Windows
    Skia FreeType build has **not yet passed on a runner** with the current workspace; gating the
    LLVM upgrade on a cache miss is not enough (CI fix for the orchestrator). The Q10 prebuilt
    fallback (repo variable `SC_WINDOWS_SKIA_PREBUILT=1`) was never used and is gone (2026-12-25):
    the source build passes on the runner with the LLVM that `.github/actions/setup` installs.
  - Build time: a clean whole-workspace dev build including the Skia FreeType build took 4 min 17 s
    wall [M1:scaffold] and 233 s on a heavily loaded machine (Skia build script 118 s)
    [M1:ci-green].
  - Each distinct feature set builds Skia again: `cargo clippy` and `cargo test` got different
    skia-bindings hashes, and the shared `target/skia` held 7 full Skia builds during stage 1
    [M1:text]. The CI cache key is skia-bindings version + the root manifest's skia-safe line +
    `.cargo/config.toml` (ADR-038, CI).

## ADR-019: Emoji font is Noto Color Emoji COLRv1
- **Status:** Accepted (owner approved M0 on 2026-11-19 without objecting to this proposal).
- **Decision:** Bundle Noto Color Emoji COLRv1 v2.051 (OFL, 5.0 MB), pinned by commit and SHA-256.
  Keep CBDT (10.7 MB, bitmaps 109–136 px that go soft at 4K sizes) documented as a fallback [S4].
- **Consequences:** Emoji look the same in preview and export on every OS, independent of system
  fonts. Emoji currently get no outline or glow pass.

## ADR-020: Bundled fonts
- **Status:** Accepted with the owner's condition applied (2026-11-19: "don't use any that don't display correctly"). Three fonts replaced; see the update below.
- **Decision:** 13 fonts plus emoji: Inter, Montserrat, Oswald, Bebas Neue, Playfair Display,
  DM Serif Display, Courier Prime, Special Elite (Apache-2.0), Caveat, Permanent Marker (Apache-2.0),
  Pacifico, Tilt Neon, Fredoka. All were checked in google/fonts at `cc5661d` [S4].
  - System fonts come only through fontdb (path plus face index, loaded via FreeType).
  - Projects store font hashes, so export can warn when a font is missing.
- **Alternatives:** Swap the two Apache fonts for OFL ones if the owner wants OFL only.
- **Update 2026-11-19 ([font check](../spikes/04-skia-text/REPORT-fonts.md)):** all 13 rendered
  through the app's FreeType path with Latin-1, Latin Extended-A, punctuation, emoji, every weight
  and every text style.
  - **Dropped:** Fredoka (15 missing letters such as Đ đ, and 103 accented letters with the accent
    beside the letter), Permanent Marker (118 of 128 Latin Extended-A letters missing, and they
    vanish silently), DM Serif Display (11 missing letters and misplaced accents on 30 more).
  - **Replacements** (OFL, verified the same way): **Baloo 2** (rounded), **Sedgwick Ave Display**
    (marker), **Abril Fatface** (display serif).
  - **Final list (13):** Inter, Montserrat, Oswald, Bebas Neue, Playfair Display, Abril Fatface,
    Courier Prime, Special Elite (Apache-2.0), Caveat, Sedgwick Ave Display, Pacifico, Tilt Neon,
    Baloo 2, plus Noto Color Emoji COLRv1. Small remaining gaps are rare letters (ſ, ŉ, Ĳ, ′ ″, ặ)
    listed per font in the report.
  - **Rules for the text engine (M4):** pick weights with font arguments (`wght`), never
    `FontStyle::bold()` on a variable face (it gives a different, synthetic-looking bold); set
    each family's default instance explicitly (Montserrat's axis default is Thin); NFC-normalize
    text before layout; count unresolved glyphs and warn in the UI, because several fonts draw
    nothing for a missing letter.

## ADR-021: Text rendering and compositor colour handling
- **Status:** Accepted (owner approved M0 on 2026-11-19 without objecting to this proposal).
- **Decision:**
  - **Layout:** Skia paragraph layout, done once in 1080p reference units.
  - **Rasterizing:** rasterize each text item at output scale into premultiplied RGBA8 and cache it
    under the key (text, style, font IDs, scale). Hinting off, subpixel positioning on.
  - **Animations:** rotation, opacity and animations are compositor transforms on the cached
    texture.
  - **Reveal order:** typewriter and word-by-word reveals take their order from
    `getClosestGlyphClusterAt` / `getRectsForRange` (UTF-16), never from `extendedVisit`
    `utf8Starts`. That field is wrong on continuation lines in Skia m157 (a bug found and fixed in
    [S4]).
  - **Layers:** cache the box and the text as separate layers, so tiles do not cut boxes and glow is
    not clipped.
  - **Colour:** use `Rgba8Unorm` for the text textures and the render target, which means blending in
    gamma space, as Cap does [cap-render-decode]. Use the same choice in the CPU reference.
    Exported PNG and golden files carry an sRGB chunk.
- **Evidence [S4], quiet** (sum over the 11 test items, warm / cold, median of 30 reps;
  `out/bench-quiet.md`, then the three re-runs from the consistency pass in brackets):
  - Layout: 0.45 / 0.58 ms [0.44 / 0.55–0.56].
  - Raster at 1080p: 4.27 / 9.67 ms [3.91 / 9.10–9.13].
  - Raster at 4K: 15.91 / 26.73 ms [15.18–15.33 / 26.09–26.33].
  - GPU composite of 11 quads: 0.441 ms at 1080p [0.413–0.638], 0.765 ms at 4K [0.625–0.789].
  - Readback: 1.247 ms at 1080p [1.230–1.749], 6.923 ms at 4K [5.464–6.703].
  - The earlier figures (layout 0.21 / 0.32, raster 3.82 / 8.68 and 14.5 / 25.1, composite
    0.56 ms, readback 1.2 / 5.4 ms) came from the verifier's runs, which were not saved; they are
    withdrawn.
- **Consequences:** Re-rasterizing at 4K goes on a worker thread. RTL and complex scripts are
  untested.

## ADR-022: CPU reference renderer for tests
- **Status:** Accepted (spec).
- **Decision:** A CPU path that reproduces the compositor's sampling and blending, used for golden
  images in CI without a GPU. Tolerance against the GPU: max 2, mean 0.01 on Metal. CI starts at
  max 3 until WARP and lavapipe are measured.
- **Evidence [S4]:** GPU vs CPU max difference 1, mean 0.00059 at 1080p (0.00030 at 4K), and
  animation frames max 1. The same in the saved quiet run (`out/bench-quiet.md`), the saved E-core
  proxy run (`out/bench-ecore-proxy.md`) and the three re-runs from the consistency pass. (The
  earlier "identical in all 4 runs" referred to unsaved verifier runs.)
- **Consequences:** In the spike, the CPU and GPU paths share the affine and quad code. The real
  reference needs independent transform tests (geometry unit tests), or a shared bug would go
  unnoticed.
- **M1 update (2026-11-20):** the M1 compositor is stricter than this ADR's tolerance. Every stage
  (BT.709 YUV → RGB with nearest 4:2:0 chroma, a k×k integer box prefilter with
  k = floor(src/dst) per axis capped at 64, an 8-bit fixed-point bilinear step, premultiplied
  blending over the background, and RGB → I420 with centre-sited 2×2 chroma) is fixed-point i32
  maths shared line for line by the WGSL shaders and `cpu::render_cpu`. GPU vs CPU on Metal: max
  0, mean 0 for every aspect at scales 1, 0.5, 0.25, 0.140625 and 2, in RGBA8 and I420; YUV → RGB
  → YUV round trip max 0 [M1:render]. Geometry has its own property tests (100k contain-fit cases,
  [M1:geometry]). Software adapters and DX12/Vulkan/GL were not exercised; CI's Ubuntu job runs
  the render tests on lavapipe with `SC_REQUIRE_GPU=1`.

## ADR-023: How Cap's MIT crates are used
- **Status:** Accepted (owner approved M0 on 2026-11-19 without objecting to this proposal).
- **Context [cap-mit-crates]:**
  - Only the `cap-camera*` and `scap-*` families are MIT.
  - Every MIT crate depends on the AGPL `workspace-hack`, whose manifest pulls in a reqwest fork and
    other networking crates.
  - Some Windows crates call AGPL helpers (`cap-d3d-adapter`, `cap-mediafoundation-utils`).
  - `scap-targets` has no license field, so we treat it as not confirmed MIT.
- **Decision:**
  - Never depend on Cap through git or path.
  - On macOS, write our own objc2 code and read Cap's MIT crates only for design. Nothing has been
    adapted, and THIRD_PARTY.md says so.
  - For Windows camera support (M6), vendor and adapt `cap-camera-windows`,
    `cap-camera-mediafoundation` and `cap-camera-directshow` at `880ec89`:
    - keep their MIT license text and add a THIRD_PARTY.md entry;
    - strip `workspace-hack`;
    - replace the `cap-mediafoundation-utils` buffer lock with clean-room code;
    - add tests.
  - Never adapt `scap-targets`.
  - Ban `workspace-hack`, `cap-d3d-adapter`, `cap-mediafoundation-utils`, `cap-cursor-info` and
    `cap-cpal-ffmpeg` in cargo-deny.
- **Consequences:** No Cap code is in the repo today. Every AGPL Cap crate was read for design only
  and is described in our own words in the research notes.

## ADR-024: License enforcement in CI
- **Status:** Accepted (owner approved M0 on 2026-11-19 without objecting to this proposal).
- **Decision:**
  - Use cargo-deny 0.22.0 (fall back to 0.21.0) and cargo-about 0.9.3.
  - Allow MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception, BSD-2/3-Clause, ISC, Zlib, Unicode-3.0
    and CC0-1.0.
  - Allow MPL-2.0 only as a named exception, and WTFPL only for ffmpeg-next / ffmpeg-sys-next on
    Linux.
  - Ban gifski, imagequant and the Cap crates in ADR-023.
  - For npm, run `pnpm licenses list --prod --json` with an allowlist [ecosystem].
- **M1 update (2026-11-20, [M1:ci]):**
  - Five named MPL-2.0 exceptions, all unavoidable with Tauri 2 and used unmodified (file-level
    copyleft only): `cssparser`, `cssparser-macros`, `selectors`, `dtoa-short` (tauri-utils →
    dom_query, HTML/CSP processing of the bundled UI) and `option-ext` (tauri → dirs → dirs-sys).
  - HTTP clients are banned (`reqwest`, `hyper`, `ureq`, `isahc`, `curl`, `curl-sys`,
    `attohttpc`, `surf`). reqwest and hyper are in Cargo.lock only as Tauri's Android/iOS
    dependencies; `scripts/ci/deny.sh` proves with `cargo tree --target <each desktop target> -i`
    that nothing builds them. On Linux, `soup3` arrives through webkit2gtk (the system WebView) and
    is not banned [M1:scaffold].
  - `[advisories]` uses `unmaintained = "workspace"` and `yanked = "deny"`.
  - The npm gate checks production packages strictly and also dev packages, because svelte is a
    devDependency compiled into the bundle; the only dev exception is lightningcss (MPL-2.0, a
    Vite build tool, not shipped).
  - cargo-about 0.9.3 installs its binary only with `cargo install cargo-about --features cli`.
  - Results: the `licenses` CI job (cargo-deny, pnpm licenses, netcheck, cargo-about notices)
    passed in runs 44695891492 and 44705677113 [M1:ci-green]; details in LICENSES §2.

## ADR-025: Playback clock
- **Status:** Accepted (owner approved M0 on 2026-11-19 without objecting to this proposal).
- **Decision:**
  - When an output device exists, the cpal output position (minus device latency) is the master
    clock. Otherwise, use a monotonic wall clock.
  - The clock starts only after the audio callback confirms playback.
  - Re-seek audio when it drifts more than 40 ms from the video.
  - Keep one output stream open for the whole editor session [cap-editor-export].
- **Consequences:** Cap drives playback from video, so there is no reference implementation of an
  audio-master clock. The M3 editor work must test this.

## ADR-026: Tauri `macOSPrivateApi` is no longer needed
- **Status:** Accepted (owner approved M0 on 2026-11-19 without objecting to this proposal). The spec's Platform note is updated.
- **Evidence:** Since Tauri 2.12.1, transparency and fullscreen on macOS no longer need
  `macOSPrivateApi`, and the flag does nothing [ecosystem]. [S2] ran transparent with it set to
  `false`.
- **Decision:** Leave `macOSPrivateApi` out. Note in the spec that the native preview still relies
  on wry's private `drawsBackground` key (ADR-007).

## ADR-027: Homebrew build tools installed for M0
- **Status:** Accepted (owner approved 2026-11-19).
- **Decision:** These Homebrew packages are installed and may be used for builds: cmake, nasm,
  pkgconf, ninja, meson, autoconf, automake, libtool (glibtool) and just. Homebrew ffmpeg 9.0.2
  (dynamic GPL build) is a **validation and reference tool only** and is never shipped. Agents
  install nothing else; a missing tool is reported as a blocker.
- **Consequences:**
  - gpg is not installed, so FFmpeg's signature check is skipped (ADR-013).
  - Full Xcode 27.2 is present but has not been first-launched; xcode-select points at the Command
    Line Tools. That is fine with objc2 (ADR-006). It would block cidre.
  - CI runners must install the same tools. The scripts' `--disable-autodetect` and private
    pkg-config prefix keep Homebrew libraries out of the helper builds [S1].

## ADR-028: `SCContentSharingPicker` and the macOS 15+ re-prompt
- **Status:** **Accepted** (owner 2026-11-19, on condition that Windows and Linux have equivalents; they do). See the 2026-11-19 update below.
- **Context:**
  - On macOS 15+, an app that enumerates content itself (`SCShareableContent`) gets a "bypass the
    system private window picker" alert and a periodic re-approval, reported as about monthly and
    still present on macOS 26 (one secondary source). Apple DTS named two ways to avoid it: the
    managed `com.apple.developer.persistent-content-capture` entitlement (meant for VNC-style
    products, not available to us in practice) and presenting `SCContentSharingPicker`
    (macOS 14.0+) [ecosystem].
  - The picker is a system UI: the user picks a display, window or app each time, and the app
    receives a content filter. It does not offer region dragging, our numeric W×H and aspect
    presets, or a hotkey-only start.
  - **Not tested.** Spike 3 used `SCShareableContent` only, under the dev host. Nobody recorded
    whether the bypass alert appeared, and the monthly re-prompt cannot be observed in a one-day
    milestone. Whether picker sessions really avoid the re-prompt on macOS 26 is unknown ([ecosystem]
    open item; the note there that said "test this in spike 3" was not acted on).
  - Also unknown: whether a picker-provided filter can be combined with our own-window exclusions
    (ADR-010), and how the picker behaves under the dev host vs. the signed app.
- **Options:**
  1. **Adopt** the picker as the only way to choose a source. Avoids the alert (per DTS), but drops
     the spec's region drag, presets and hotkey-first flow, and our exclusion list may not apply.
  2. **Optional source path** (recommended default): keep our own source chooser
     (`SCShareableContent`) as the primary flow, and add "Choose with system picker…" as an extra
     source that hands its filter to the same pipeline. Region capture through it would be "pick a
     display in the picker, then crop" (crop after capture, as on Windows and Linux).
  3. **Reject**: own chooser only, and explain the re-prompt in onboarding (ADR-003).
- **Proposed decision:** option 2, but only if an M1 test shows the picker path helps. M1 test, in
  the signed `com.simplecapture.desktop` app (the dev host cannot answer it):
  - record once through our chooser and once through the picker on macOS 26 and note any bypass
    alert;
  - check that the picker's filter still excludes our own windows;
  - from M1 on, log every Screen Recording prompt the owner sees during daily use, with the path
    used, so the monthly behaviour is observed rather than assumed.
  If the picker path does not avoid the alert on macOS 26, fall back to option 3.
- **Owner questions:** Is a system picker acceptable as an optional path? Is "pick a display, then
  crop" acceptable for regions, or must region selection always be our own overlay?
- **Update 2026-11-19 (condition met; [research](research/pickers-and-hotswap.md), spike 3b):**
  - Windows has `GraphicsCapturePicker` (1803+, one window or one display) and Linux's ScreenCast
    portal *is* a system picker (mandatory on Wayland). So the condition holds on paper; none of
    the three was used interactively yet.
  - **Decision:** every OS gets a **"System picker…"** source next to our own chooser, and it can
    also be used to switch source while recording (ADR-034). Region capture through it = pick a
    display, then crop with our overlay.
    - macOS: `SCContentSharingPicker` (configured and checked without presenting in spike 3b), with
      `excludedBundleIDs`/`excludedWindowIDs` for our own UI and `presentPickerForStream` for
      switching.
    - Windows (M6): `GraphicsCapturePicker` via `IInitializeWithWindow`.
    - Linux (M6): the portal dialog, `persist_mode = 2`, restore token saved.
  - **Why this matters more now (ADR-003 update):** without a signing identity, release builds
    are ad-hoc signed and lose the Screen Recording grant on every update. A secondary source
    reports picker capture working with **no** Screen Recording grant and no bypass alert on
    macOS 26.5 (video only; system audio was silent without the grant). If that holds, the picker
    is the better default for release builds. M1 manual test: run the release bundle (never
    granted) and record through the picker; note any prompt or alert, and whether system audio
    works.
- **M1 update (2026-11-20, M1 plan §10 item 10), as built [M1:mac-sck, M1:app-integration]:**
  - The picker's modes are set once per launch: single window, single app, single display
    (read back as 21), `maximumStreamCount = 0`, `excludedWindowIDs` = our registered overlays plus
    the request's windows. Agents configured and read it back but never presented it (it would take
    focus).
  - Switching through the picker = `present()` plus a new make-before-break stream from the picked
    filter, not `present(for:)` with an in-place filter update ([S3b] saw wrong-size frames from
    that). Picks made for purpose "switch" switch inside the app core, so the driver, tray and
    picker share one path; before the integration fix a picker pick during a recording did nothing.
  - "Pick a display, then a region" = `PickedSource.region_pt` + `sourceRect`.
  - `update_exclusions` on a picked stream returns Unsupported until the release-bundle test shows
    that a rebuilt filter keeps picker consent.
  - Still open, owner only (MANUAL_TEST P1–P7 and B0–B6): never-granted picker recording, system
    audio on the picker path, behaviour after a rebuild, and `excludedWindowIDs` on a picked display
    with the floating bar visible.

## ADR-029: VP8 exports are BT.601 (exception to Pitfall 5)
- **Status:** Accepted on the orchestrator's recommendation (owner 2026-11-19: "I have no clue. Is this ok?"). VP8 cannot carry a Rec.709 tag that players honour, so BT.601 is the only way VP8 files show correct colours. Spec Pitfall 5 now carries the exception. The owner may still overrule it.
- **Context [S1]:** The VP8 bitstream cannot signal BT.709, and FFmpeg's VP8 decoder ignores the
  WebM container's colour elements, so a BT.709-encoded VP8 file decodes with the BT.601 matrix in
  FFmpeg-based players and many browsers, shifting colours. The spike converts VP8 to the BT.601
  matrix inside the filter graph and tags it `smpte170m`: decoded colour-patch error 4/255 (all
  BT.709 outputs: 1–3/255).
- **Decision (proposed):** VP8 is the one export that is not Rec.709: BT.601 matrix,
  limited range, primaries and transfer still BT.709, matrix tagged `smpte170m`. Its recipe and
  test say so explicitly.
- **Alternatives:** Keep BT.709 and accept wrong colours in some players (rejected: violates the
  intent of Pitfall 5 more). Drop VP8 from WebM (the spec lists it, so that is the owner's call).
- **Consequences:** The spec's Pitfall 5 gets a one-line VP8 exception once the owner agrees.

## ADR-030: Two workspace crates beyond the spec's suggested layout
- **Status:** Accepted (owner 2026-11-19: "Two extra code crates. Sure.").
- **Decision (proposed):**
  - `crates/geometry`: the spec's "one pure geometry module" as its own crate, with no GPU
    dependency, so UI hit tests, the CPU reference renderer and unit tests use it without pulling
    in wgpu.
  - `crates/preview`: the `PreviewSink` implementations (native CAMetalLayer surface on macOS,
    webview frames elsewhere, ADR-007), separate because the transport differs per OS.
- **Alternatives:** Keep geometry as a module inside `render`, and preview inside `app` or
  `render`. Simpler workspace, but `render` then drags wgpu into the UI-side and test users.
- **Evidence:** None beyond design reasoning; no spike built either crate.

## ADR-031: Optimize dependencies in dev builds
- **Status:** Accepted (owner approved M0 on 2026-11-19 without objecting to this proposal).
- **Decision (proposed):** `[profile.dev.package."*"] opt-level = 3` in the workspace, so decode,
  render, Skia and image code is usable in debug builds while our own crates stay debuggable.
- **Consequences:** Slower clean debug builds, faster debug runs. **Not measured in M0** (every
  spike benchmarked release builds only). Measure clean and incremental dev build times in M1 and
  drop this if the cost is high.
- **M1 result (2026-11-20): keep it.** [M1:ci-green], M3 Pro under heavy load (load average 30–50,
  so upper bounds), `cargo build --locked --workspace --timings`: clean build with deps at
  opt-level 3: 233 s wall, 1395 s CPU; with deps at opt-level 0: 132 s wall, 530 s CPU. So opt-level 3
  costs about 100 s wall and 2.6× the CPU on a clean build. Incremental builds after real edits are
  unaffected: `app/src/main.rs` 1.6 s (opt 3) vs 2.5 s (opt 0); `crates/geometry/src/lib.rs`, which
  rebuilds all 15 workspace crates, 3.5 s vs 4.1 s. The scaffold measured a clean build of 4 min 17 s
  and incremental builds of 3.26 s (`crates/core`) and 11.10 s (the app) [M1:scaffold].

## ADR-032: Project folder naming
- **Status:** Accepted (owner approved M0 on 2026-11-19 without objecting to this proposal).
- **Decision (proposed):** `Movies/Simple Capture/<YYYY-MM-DD HH.MM.SS> <title>.sc/` (ARCHITECTURE
  §6): sortable by date, no `:` (invalid on Windows), and a `.sc` suffix so the Library and the
  recovery scan can recognise project folders.
- **Open points for the owner:** Whether to keep the `.sc` suffix at all (Finder shows it as part
  of the name unless we declare a package type, and `.sc` is used by other software); whether the
  folder should be a macOS package (one icon in Finder) or a plain folder (raw tracks visible).
- **Evidence:** None; no spike created project folders in this layout.

## ADR-033: Output canvas: aspect ratio, contain fit and letterbox background
- **Status:** Accepted (owner requirement 2026-11-19; details chosen by the orchestrator, the owner
  may adjust them). Design: [canvas-and-source-switching](research/canvas-and-source-switching.md).
- **Decision:**
  - The output is a canvas with aspect `original | 16:9 | 4:3 | 1:1 | 9:16` (4:5 reserved), stored
    as an exact ratio. "Original" is the first screen segment's shape, resolved at record start;
    the recorder panel says so, because later sources are letterboxed into that shape.
  - Every screen segment is contain-fit separately: `s = min(Wc/w, Hc/h)`, centred, edges snapped
    to whole pixels. Cover + pan is a later nice-to-have.
  - The uncovered area is filled with a solid colour, a linear or radial gradient, or an image
    (cover-fit), rasterized by Skia into one cached texture used by both the GPU and CPU
    renderers. Images are copied into the project's `assets/` with a sha256. PNG and JPEG decode
    with the current Skia build; WebP needs the skia-safe `webp-decode` feature and is left out
    until the owner OKs it.
  - Canvas pixel size is derived, never stored: the reference size shows the source at 1:1, with
    the short side capped at 2160 for fixed aspects (long side ≤ 3840, under VideoToolbox H.264's
    4096 limit) and the long side capped at 8192 for Original. Export presets are named by short
    side (the "1080" class is 1920×1080, 1440×1080, 1080×1080, 1080×1920).
  - Text `_1080` units are relative to the canvas short side, like the camera's `size_norm`.
  - Scope wording in the spec: the letterbox background is in scope; padding, rounded corners and
    shadows around the screen stay out.
- **Consequences:** project.json `output.canvas` replaces `output.aspect`. A wide source in 9:16 is
  small (7680×2160 fills 304 of 1920 px of height); the recorder panel warns. The GIF default size
  rule (960 px width) needs a long-side version for 9:16; owner question for M5.

## ADR-034: Screen track as segments; switching source while recording
- **Status:** Accepted (owner requirement 2026-11-19; strategy measured in spike 3b on macOS).
- **Evidence ([spike 3b](../spikes/03-macos-pipeline/REPORT-swap.md), 15 runs under the dev host +
  verifier re-runs):** display ↔ 720×480 window ↔ sourceRect region every 3 s.
  - **Make-before-break** (start the new SCStream, cut on its first frame, stop the old one): gap
    0–28 ms between the last old and the first new frame (frames arrive every ~34 ms), no
    wrong-content frames in any segment.
  - Stop-then-start: 74–99 ms. Update in place (`updateContentFilter` + `updateConfiguration`):
    39–96 ms for filter changes, 1–3 transitional frames of the wrong size, and a `-3812` failure
    that leaves the stream stuck when a sourceRect config meets a window filter.
  - 58 + 18 segment files: all hevc/hvc1, BT.709 tags, correct sizes, 0 decode errors.
- **Decision:**
  - The screen track is an ordered list of segments, each with one source descriptor and one
    fragmented `.mov` (`tracks/screen-NNN.mov`), placed on the recording clock, file time 0 = the
    segment start. A gap holds the last frame. Mic, camera and system audio stay continuous.
  - macOS switches make-before-break and routes frames by stream identity; it falls back to
    stop-then-start if the new stream fails. `updateConfiguration` alone (no filter change) is used
    only for region changes on the same display (7–28 ms, no audio impact).
  - Windows (M6): a new WGC session per switch, made before the old one ends. Linux (M6):
    switching between sources picked up front (`multiple = true`) needs no dialog; any other new
    source opens a portal dialog while the screen holds its last frame.
  - Segment boundaries are hard video cuts with no audio fade. The EDL and the edit commands are
    unchanged (segments live in recording time).
  - Each segment is written to the journal when it opens and patched when it closes, so recovery
    rebuilds the list after a crash.
  - Switching UI: a "Switch source" button on the floating bar and in the tray menu, plus a hotkey,
    opening displays, windows, "Select region…" and "System picker…". A closed captured window ends
    its segment, holds the last frame and prompts for a new source.
- **M1 update (2026-11-20, M1 plan §10 items 2, 3 and 12), as built:**
  - Region changes during a recording are switches (new segment, make-before-break);
    `updateConfiguration` in place is not used in M1. `ScreenSource::start` returns after the stream
    has started, and cuts and the start gate use first-frame PTS only.
  - Order of a switch: journal `switch_begin`; journal `segment_prepare` and pre-create the new
    segment's writer; start the new stream; its first frame is the cut (`segment_open`); the old
    stream keeps running until its first frame at or past the cut, for at most two frame intervals
    + 10 ms (about 77 ms at 30 fps), so in-flight frames land in the old segment and trailing frames
    are counted; then `segment_close` (its `end_rec_ns` is still the cut) and `project.json` is
    rewritten on the control thread.
  - A new stream with no first frame within 1.5 s is abandoned. On a start failure the ladder is
    retry stop-then-start → restore the old source → source lost (`switch_failed.next` =
    `retry_stop_then_start` | `restore_old` | `source_lost` | `keep_old`). A minimized window
    target ends with `switch_failed` / `keep_old` [M1:e2e].
  - Measured live [M1:e2e, run 5, two runs]: request → cut 146.3 / 142.4 ms (display → window),
    112.7 / 114.5 ms (window → region) and 114.0 / 130.2 ms (region → display), all under the 500 ms
    target; 1 trailing frame dropped per switch; recorded gap 5.6–41.6 ms between the last old and
    first new frame; peak RSS with two native-size streams overlapping 48.3 / 47.3 MB. Switch to a
    static window (SC-STATIC): 149.3 / 151.9 ms.
  - [M1:mac-sck] measured 0 wrong-content frames in 5 runs; the gap at the new stream's first frame
    exceeded 34 ms in 6 of 15 switches (worst 41.7 ms, one extra 120 Hz vsync, mostly when the
    7680×2160 display stream starts), while the best switch point inside the overlap was 0–20.8 ms
    every time. The router cuts at the first frame, so gaps up to about 42 ms remain possible.
  - Synthetic timings with real AVAssetWriter files [M1:record-session, `session_macos`, 11
    switches, median / max]: `switch_begin` → `segment_prepare` 4.0 / 11.4 ms, `segment_prepare` →
    cut 60.2 / 88.5 ms; stop-then-start gap 64 ms.
  - Source lost: a closed window gives no SCK error, only one Suspended frame; a watcher reports
    `SourceLost` about 80 ms after the close [M1:mac-sck]. e2e: lost at 4.13 s, last s0 frame
    4.09 s, s1 opened by the scripted switch at 7.15 s [M1:e2e].
  - Over 30 minutes with a switch every 5 minutes: 6 segments, 0 switch failures, 0 drops
    [M1:soak].

## ADR-035: macOS system audio comes from its own SCStream, and audio gaps are filled with silence
- **Status:** Accepted (required by ADR-034; measured in spike 3b).
- **Evidence:** spike 3 took system audio from the screen's SCStream, and every filter change or
  restart of that stream lost 60–171 ms of system audio. Worse, AVAssetWriter's AAC input closes
  timestamp gaps instead of keeping them, so everything after a gap played 0.08–0.48 s early.
  A separate audio-only SCStream had 0 gaps over 1 ms in 13 of 13 runs, and its file length matched
  the host-time span. Mic: 0 gaps in 20 of 20 runs.
- **Decision:**
  - System audio is captured by a dedicated SCStream for the whole recording (minimal video
    config, `capturesAudio`, `excludesCurrentProcessAudio`). Screen streams carry video only.
  - "Only the captured app" follows the active segment by updating the audio stream's filter;
    display and region segments use "All".
  - Every audio writer (mic, system audio, on every OS) inserts silence for any timestamp gap, so
    audio never drifts early.
- **M1 update (2026-11-20, M1 plan §10 item 15), as built:**
  - Overlap trimming is symmetric with gap filling: the filler re-anchors audio to host time and
    corrects device clock skew in small steps, each at most the threshold plus one buffer.
    `gap_threshold_ns` is 2 ms. At ±100 ppm over 30 simulated minutes: 89 fills or trims, each
    exactly 2.0 ms [M1:record-session]. Resampling is not used.
  - Soak [M1:soak]: mic and system audio 0 gaps, 0 overlaps, drift 0.0 ms over 30 minutes. The
    mic's `health.frames` was 13,824 samples (288 ms) above duration × rate while its file was
    exactly 1800.0 s; the surplus does not grow with run length and is probably counted before the
    start trim (minor, open).
  - Track ends: mic, camera and system-audio files end at the stop time, and a missing audio tail
    (in-flight buffers that never arrive, 40–60 ms) is filled with silence [M1:e2e fix, 6bb31a8,
    9413bbd].
  - App mode follows the active segment with `updateContentFilter`: 144–178 ms per change, with a
    76–95 ms timestamp hole around it that the filler closes [M1:mac-sck]. App-audio isolation
    caveat: ADR-010 M1 result.

## ADR-036: M1 dependency set, git policy and plan-level answers
- **Status:** Accepted (owner 2026-11-19).
- **Decision:**
  - New dependencies approved by the owner: tracing-subscriber, sha2, serde_json, anyhow, libc,
    pollster, bytemuck (Rust); svelte-check, @tsconfig/svelte (npm, dev only); GitHub's own CI
    actions pinned by commit; local `cargo install` of cargo-deny 0.22.0 and cargo-about 0.9.3; the
    ubuntu:24.04 Docker image for a local Linux build check. Full list with licences:
    docs/M1_PLAN.md §9.
  - Git: agents may branch, commit, use worktrees, merge, rebase and push to the public origin
    (never recordings or secrets). M1 work happens on branch `m1`.
  - Project folders are plain folders with the `.sc` suffix (ADR-032). Click highlight: SCK
    `showMouseClicks` on macOS 15+, own drawing in M7. Quick export caps the long side at 3840.
    Backgrounds: PNG and JPEG. Windows CI may temporarily use prebuilt Skia if the FreeType build
    fails there.
  - Test binaries never take focus from the owner (CLAUDE.md).


## ADR-037: M1 plan-level choices (M1 plan §10) and their results
- **Status:** Accepted (made by the M1 plan, 2026-11-19, under the owner's "you figure this out";
  logged at M1 close, 2026-11-20). The owner may revisit any of them at the ★ review.
- **Decision and result**, by §10 item. Items 2, 3, 9, 10, 11, 12 and 15 changed earlier ADRs and are
  recorded there.
  1. **CPU upload in M1 export.** Decoded NV12 planes are uploaded to wgpu from mapped buffers
     (`R8Uint` + `Rg8Uint` textures); the zero-copy IOSurface import of [S3] moves to M3. Same path
     on every OS and on the synthetic platform. Quick export speeds with it: CODEC_MATRIX §2.7.
  2. Region changes are switches: ADR-034 M1 update.
  3. `ScreenSource::start` returns after start; cuts use first-frame PTS: ADR-034 M1 update.
     First-frame latency [M1:mac-sck]: display 158 ms, window 63 ms, application 347 ms, regions
     161–360 ms.
  4. **No new utility crates where std suffices.** Held: `Cargo.lock` did not change after the
     scaffold (every merge report), and no package filed a lockfile change request.
  5. **Live tests** run through `scripts/test-live.sh` under the dev host and fail when 0 tests
     ran; a debug-build TCC tripwire makes plain `cargo test` fail instead of touching TCC. Result:
     14 `sck_live` tests pass under the host [M1:mac-sck]; running `simple-capture sources`
     outside the host exits 1 with the tripwire message naming `run.sh` [M1:cli]. Release builds
     have no tripwire, so the test that checks it runs in debug builds only.
  6. **Camera track recorded in M1** without a bubble: 53,975 camera frames, 0 dropped, in the
     30-minute soak [M1:soak].
  7. **`cursor.jsonl` deferred.** Q5: click highlight uses SCK `showMouseClicks` on macOS 15+ only
     (hidden on 14); our own click drawing and `cursor.jsonl` clicks wait for M7.
  8. **M7 items stay in M7:** pause/resume, countdown, start/stop and pause hotkeys, Restart.
     `Session::pause/resume` return `Unsupported`; the schema's `pauses`, `RecClock` pause maths and
     the journal `pause`/`resume` events exist and recovery folds them, so M7 needs no migration.
     The mic level meter and debug overlay are on no milestone line; STATUS §4 proposes M7.
  9. Own-UI exclusion rule: ADR-010 M1 result (owner question on the tray menu).
  10. Picker: ADR-028 M1 update.
  11. Probe-size rule: ADR-009 M1 update.
  12. Switch timing and failures: ADR-034 M1 update.
  13. **Sleep stops and finalizes** the recording (`stop.reason = sleep`) with a notice after wake;
      with no pause in M1 there is no resume across sleep. The driver's simulated-sleep flow passes;
      the `StoppedForSleep` notice is now emitted before the finalized state (it used to race the
      exit) [M1:app-integration]. A real sleep is an owner step (MANUAL_TEST H5).
  14. **Quit, SIGTERM and logout stop gracefully** and cancel an export; a project is `recovered`
      only after a real crash or kill. Driver flows [M1:app-integration]: Quit then relaunch stays
      `finalized`; SIGTERM to `run.sh` gives stop reason `signal`; `kill -9` then relaunch gives
      `recovered` with the launch notice; Quit during an export leaves no `.part` and no ffmpeg
      process. e2e step 14: SIGTERM and a `stop` line on stdin both finalize [M1:e2e]. Logout was
      not tested by agents.
  15. Audio overlap trimming: ADR-035 M1 update.
  16. **App identity is `AppRef { pid, bundle_id? }`.** The project schema gains `app_pid` on
      application sources and makes `app_bundle_id` optional; `region_pt` is display-local
      (ARCHITECTURE §6). The CLI records an application by `app-pid:` and adds the bundle ID when
      it finds one [M1:cli].
  17. **`session.log`** is written by `sc_core::sessionlog` from record and recovery
      (`<rfc3339> <host_ns> LEVEL msg`, one write per line, no fsync), not through a tracing
      subscriber; app and cli own their subscribers. The session writes one `config {…}` line at
      start with the requested settings [M1:e2e].
  18. **`run.sh`** forwards INT/TERM/HUP to the child, exports `SC_DEV_HOST=1`, always writes a pid
      file and supports a stdin FIFO (`SC_DEV_STDIN`). Script change only; the signed host bundle
      is untouched [M1:scaffold].
  19. **Whole-app exclusion re-test** (ADR-010) moves to the owner's release-bundle test via
      `open -n --env SC_EXCLUSION=app -a "Simple Capture"` (MANUAL_TEST B4); per-window exclusion
      stays the default. Not run yet.
  20. **Overlays are repositioned** onto the target display before they show; the pick overlay
      follows the cursor across displays [M1:app-shell]. Only one display was connected, so the
      non-main-display paths were skipped in every live test (e2e step 11, the `sck_live`
      non-main test) and are an owner step (MANUAL_TEST S7).
  21. **Release bundle config** lives only in `app/tauri.bundle.conf.json`, so plain builds work
      everywhere. The built bundle was inspected, never launched: app and both helpers signed
      `adhoc,runtime`, both entitlements present, three usage strings in Info.plist
      [M1:app-shell].

## ADR-038: M1 implementation choices made inside packages
- **Status:** Accepted (package decisions within frozen contracts, 2026-11-19/20; listed so the
  ★ review can see them). Source: each package's report.
- **core** [M1:core]:
  - Project folder titles are capped at 100 UTF-8 bytes (cut at a char boundary, never leaving a
    dangling ZWJ or variation selector); `/ \ : * ? " < > |` become `-`; an empty title becomes
    "Recording"; collisions get " 2", " 3".
  - `is_project_dir` = a `.sc` folder holding `project.json` or `journal.jsonl`.
  - A missing journal reads as empty; a torn last line is skipped and flagged; a torn line that
    later appends pushed into the middle counts as unknown.
  - `segment_at` returns None in gaps; holding the previous frame is the caller's job.
  - `ProjectLock`: `.lock` with `<pid> <uuid>`; on unix a lock whose pid is dead is stale and taken
    over; on Windows an existing lock always counts as held (a crashed Windows recording stays
    locked until the file is deleted). This makes `kill_synth` mid-s0 / mid-s1 fail on
    windows-2025 (`Locked` instead of `Recovered`, run 44710191597); needs a fix or a Windows skip
    before CI can be green. `fsync_dir` is a no-op on Windows.
  - Journal appends are one write + fsync (F_FULLFSYNC on macOS); not measured, fine at journal
    event rates.
- **geometry** [M1:geometry]: edge rounding uses exact rationals, round half up; the reference long
  side is computed from the even-rounded short side, so a reference whose short side equals a
  preset class gives exactly that preset; extreme Original ratios (beyond 4096:1) also clamp the
  long side at 8192; with no segments the reference short side is 1080; `cover_src_rect`'s `focus`
  is the normalised crop centre, clamped inside the image; `aspect_locked_resize` `Move` takes the
  new top-left corner, "Match frame" = `Some(canvas ratio)`, Free = None.
- **synthetic platform** [M1:platform-synth]: one PTS-ordered scheduler thread per platform, so runs
  are reproducible; after a newer stream's first frame the old stream sends exactly
  `trailing_after_new_stream` more frames (default 0) and goes quiet; `.sctrk` tracks are
  RLE-compressed with unbuffered length-prefixed records; `AudioReader::read` returns f32 samples
  in whole frames (the meaning every reader now follows).
- **decode** [M1:decode]: `held` is true only when the frame is not the active segment's own frame
  at t; a held frame reports the segment, `frame_px` and `content_px` it came from;
  `TrackAudio::read` always fills the buffer (silence past the end); the audio start comes from
  `first_sample_offset_ns`, not `first_sample_file_ns()`.
- **render**: fixed-point maths shared by GPU and CPU (ADR-022 M1 update). The background is
  re-uploaded every frame (about 33 MB at 4K); an upload cache keyed on the `BackgroundCache` Arc is
  a later optimisation [M1:render].
- **text** [M1:text]: linear gradients use the CSS angle convention (0° up, clockwise), so export
  matches the UI preview; every background is forced opaque; gradients interpolate in
  sRGB-encoded values; the cache key is FNV-1a (`DefaultHasher` is not stable across Rust
  versions); images sample mipmapped trilinear when shrinking and Mitchell cubic when enlarging;
  image fit Contain letterboxes on black. `build_info`: FreeType true, milestone 157, JPEG decode
  true, WebP false.
- **helpers** [M1:helpers]: `sweep_stale` removes only `<name>.<ext>.part` files with an export
  extension (mp4, mov, m4v, gif, webm, mkv, wav, m4a) idle for at least 60 s; commit hard-links
  (check-then-rename fallback) and never overwrites; a failed commit deletes the `.part`; `finish`
  reports a non-zero exit in `ExitReport.code`, not as an error; cancel is SIGTERM to the process
  group, 1.5 s, then SIGKILL (measured within 1500 ± 300 ms).
- **export** [M1:export]: frames are tagged with `setparams` as well as output tags (FFmpeg 9 lets
  untagged frame properties override `-color_*`); the mix WAV is `<out>.wav.part` next to the mp4
  `.part`; a size class at least as large as the reference falls back to the reference; for
  Original with several segments the size-class ratio comes from `canvas.ratio`.
- **record, session** [M1:record-session, M1:e2e]:
  - `Tuning` defaults: screen queue 3 (SCK `queueDepth` 6; video drops the newest frame when
    full), camera queue 8 ([S3] saw camera writer bursts), audio queue 256 (about 2.5 s of 10 ms
    buffers, so audio never drops), gap threshold 2 ms, start timeout 5 s, switch first-frame
    timeout 1.5 s, `FramesDropping` at 2 % over 10 s, disk warning at 2 GB and stop at 500 MB
    (start needs 2 × stop = 1 GB), fragment interval 1.0 s (ADR-008 owner question), default HEVC
    0.05 bits per pixel [M1:mac-av].
  - The old-stream drain and the 16-frame early buffer (ADR-034, ADR-011 M1 updates);
    `segment_close` is journaled after the drain.
  - s0 starts at rec 0; screen frames with PTS ≥ stop are dropped; continuous tracks end at the
    stop; audio tails are padded with silence (fixes from `just e2e`).
- **record, recovery** [M1:record-recovery, M1:kill-recovery-test]:
  - Frameless screen segments and **0-byte track files** (a writer killed before its first append)
    are dropped with a warning, file kept, without marking the project damaged (empty-file rule:
    merge fix 76426a6, test `kill_after_segment_open_with_zero_byte_segment_file`).
  - Unreadable non-screen tracks are dropped from tracks, `audio_mix` and overlays, and the project
    is marked `damaged`.
  - Recovery details go to `recording.extra.recovery = {dropped: [...], notes: [...]}`.
  - `AlreadyFinal` is decided before taking the lock, so a second run writes nothing; per-project
    errors during `scan` are reported as `Damaged` and the scan continues.
- **cli** [M1:cli]: `display:N` and `@DISPLAY` try an exact display ID first, then a 1-based index;
  `--own-test-window T=SECONDS`; the own test window is a borderless non-activating NSPanel shown
  with `orderFrontRegardless` only after it is excluded; the probe cache lives in the app data
  folder (`~/Library/Application Support/com.simplecapture.desktop`, override `SC_DATA_DIR`);
  default title "Recording"; if the session finalized itself (disk, sleep) the CLI still prints the
  folder and exits 0; a second signal kills the process. Headless binaries that build SCK window or
  app filters must first create an accessory NSApplication, or SCK aborts with `CGS_REQUIRE_INIT`
  [M1:e2e].
- **capture-macos** [M1:mac-sck, M1:mac-av, M1:e2e]:
  - Regions use `sourceRect`, no crop: 617×283.5 pt → 1234×566 px, 1×1 pt → 2×2 px, 1121×641 px →
    1120×640 px (pixel sizes floored to even), content verified. `method` is `source_rect`.
  - `content_px` uses SCK's scale factor (it was in points on Retina, which would have exported only
    the top-left quarter; e2e fix 4c0883b).
  - Application capture picks up a second window opened mid-recording 66–77 ms after it appears.
  - `MacOverlays::configure` swaps the window's class to a non-activating NSPanel subclass and puts
    the original class back before `close`; without that, AppKit's KVO throws on macOS 26 when the
    window closes.
  - Camera and mic `start()` require `authorized` and never call a request API, so they cannot
    prompt; `DeviceLost` comes from the device watcher; a writer that never got a sample is
    cancelled and reports 0 samples; probe durations come from the edit-aware track time range
    (raw AAC packets add about 61 ms of priming).
  - The live `show_mic_modes` test runs only with `SC_LIVE_MIC_MODES=1`, because it opens Control
    Center's panel on the owner's screen.
- **app and UI** [M1:ui, M1:app-shell, M1:app-integration]: the app sets the accessory activation
  policy and never activates; seven windows are created hidden and configured at launch;
  `app/build.rs` writes a placeholder `ui/dist/index.html` so a fresh checkout builds; overlays get
  their purpose from a UI event `overlay-context` (fallback: hash query, then the display under the
  window, then the main display); overlay UIs emit `region-selected`, `source-picked` (own chooser)
  and the cancel events, while Rust emits `source-picked` for the system picker; new events
  `launch-tasks-done` and the UI-only `ui-log` (CSP violations and uncaught errors go to the app
  log); capabilities add `core:window:allow-show` / `allow-hide`.
- **CI** [M1:ci, M1:ci-green]: fast job (no Skia or Tauri) and full job per OS; Skia build cached
  apart from `target/`, keyed on skia-bindings version + the root manifest's skia-safe line +
  `.cargo/config.toml`; `SC_REQUIRE_GPU=1` on Ubuntu only (lavapipe); `SC_ALLOW_NO_HW_ENCODER=1`
  on macOS runners with a visible warning; Windows target dir `C:\t`; tests run with
  `--test-threads=2`; LLVM 22.1.8 on a cold Windows Skia build; `kill_synth` runs with
  `--features test-hooks` on all three OSes; two real-time record tests get 100 ms extra when `CI`
  is set; the local merge check (`ci-local-fast`) also runs Windows and Linux cross-target clippy
  of the fast crate set, because cfg-gated code broke CI twice.
- **Test tooling** [M1:soak, M1:kill-recovery-test, M1:e2e, M1:app-integration, merge reports]:
  - Soak sync points are bursts of 5 flashes 2 s apart, averaged (one flash sits on the 33 ms frame
    grid, the size of the threshold); end sync is judged as the change in the audio − screen offset
    from start to end.
  - The kill tool arms `SC_TEST_HOLD_AT` only at switch time, lets s0's hold through, and builds
    its hooks CLI in a private target dir.
  - The live lock is machine-wide (under the main checkout's `target/`, found with
    `git rev-parse --git-common-dir`).
  - Live scripts stage binaries, working folders and recordings outside `~/Documents` (in
    `$TMPDIR`): hosted or disclaimed children of binaries under `~/Documents` hung in dyld `open()`
    on a pending Documents-folder consent. Signed binaries are copied to a new file and renamed,
    never overwritten in place (an in-place copy gets SIGKILLed at exec).
  - Shared `target/skia` hazard: a build from one worktree can link crates compiled from another
    worktree's sources, so live results from shared-target binaries may not match the branch under
    test. The kill tool builds in a private target dir for this reason.

## ADR-039: Application sources are cropped to their windows at segment start
- **Status:** Accepted (bug fix for the owner's hands-on report, 2026-11-20: at 9:16 an application
  source was fit as the whole display, so the app's windows were tiny). The owner may revisit it at
  the ★ review.
- **Evidence:** an application source used `SCContentFilter(display:including:exceptingWindows:)`
  at the display's full size with no `sourceRect`, so the frame, `content_px`, the Original ratio,
  the preview and the export all followed the display, not the app.
- **Decision:**
  - At segment start the capture crop is the union of the app's on-screen windows below the menu
    bar level (window layer 0–23, so floating panels count; status items, pop-up menus and
    overlays do not; at least 2 pt on a side, minus excluded windows), each clipped to the segment's display
    (`sc_geometry::app_bounds_pt`). It is snapped like a region (`snap_region_even_px`, Native =
    display scale, 1x = 1) and captured with `sourceRect`, so the frame is crop-sized and every
    later step (router `content_px`, Original ratio, export) follows it unchanged.
  - The crop is fixed for the segment. Windows moved or opened outside it later are clipped;
    exclusion updates (`updateContentFilter`) keep the configuration and so the crop. A source
    switch or a re-pick (own chooser or system picker, single application) starts a new segment and
    re-crops.
  - An app with no such window on the display, or whose windows cover the whole display, records
    the whole display with no `sourceRect` (as before).
  - `SourceDescriptor::Application.crop_pt` (optional, display-local points) records the crop;
    projects without it still load. The UI sizes the preview the same way from the source list
    (`appBoundsPt`, `snappedRegionSizePx` in ui/src/lib/geometry.ts mirror the Rust rules).
  - Snapshots (`SCScreenshotManager`) set `scalesToFit` so a crop or window larger than the
    preview's maximum is scaled, not clipped.
- **Result** [live, 2026-11-20, CLI under the dev host]: `record --source app:com.apple.finder
  --aspect 9:16` on a 3840×1080 pt display at 2x with one 920×436 pt Finder window: `sourceRect`
  works with the `includingApplications` display filter (no SCStream error), the segment is
  1840×872 (`crop_pt` 1781,185 920×436, `content_px` the whole frame) instead of 7680×2160, and
  the export is 1840×3272 (9:16) with the window filling the canvas width (rows 1200–2072).

## ADR-040: Source lists show only windows a person would record
- **Status:** Accepted (bug fix for the owner's hands-on report, 2026-11-20: the Windows tab listed
  menu-bar status items, the WindowServer "Cursor" window and untitled windows; the Apps tab listed
  Control Center and Dock; "Pick window by clicking" always picked the Cursor window, which is
  frontmost and always under the pointer). The owner may revisit it at the ★ review.
- **Decision:** `list` (macOS, `sck::listable`, so the CLI `sources`, the panel tabs, the switcher
  and the pick overlay agree) keeps a window only if it is on screen and overlaps a display, is on
  an app content layer (0–23, as ADR-039), is at least 40 pt on each side (the pointer, status
  items, the menu bar, tooltips and status bubbles are smaller; a title bar alone is 28 pt), has a
  non-blank title or is at least 160 pt on each side (untitled helpers such as find bars and hover
  cards are small; some real windows, such as games and video players, are untitled), is not ours
  or in `hide`, and its owner is a regular app
  (`NSRunningApplication.activationPolicy`) or an unbundled program with the accessory policy.
  Dock, Control Center, Notification Center, SystemUIServer, loginwindow and menu-bar apps are
  bundled accessory or prohibited apps, and WindowServer is not an app. The unbundled exception
  keeps the devtools fixtures (accessory so they never take focus or show in the Dock) listable for
  the live tests and driver flows. An app is listed only if it owns a listed window.
- **Not changed:** the application crop (`app_window_frames`, ADR-039) still counts every window of
  the app on a content layer, 2 pt or more, titled or not, so the UI's preview size estimate from
  the list can differ when such a window lies outside the listed ones. Following app audio for a
  window source looks the owner up directly (`ScreenSource::window_app`), so it works for windows
  the list hides.
- **Result** [live, 2026-11-20, CLI `sources` under the dev host, one 3840×1080 pt display]: before,
  37 windows and 10 apps (WindowServer, Control Center, Dock, LanguageTool's full-display overlay at
  layer 3, Chrome's tooltip and status bubble); after, only titled layer-0 windows of Chrome, Slack,
  Claude, Messages, Notion, Asana and Moonlight, and those 7 apps. The frontmost listed window is a
  real app window, so the pick hit test lands on it.

## ADR-041: M2 camera bubble: placement, defaults and build approach

- **Status:** Accepted by the owner (2026-11-20); the placement part is superseded by ADR-043.
- **Context:** M2 adds the live camera bubble (SPEC Camera overlay). The camera position is stored
  in the output frame (canvas-normalized `CameraKey`), but the screen shows that frame truthfully
  only for a whole-display source with the Original frame.
- **Decision:**
  - Whole-display source, Original frame: the floating bubble is the placement; its spot on screen
    is its spot in the video.
  - Window, app and region sources, and letterboxed frames: a floating bubble stays on screen so
    the user sees themselves, and a stage preview window (live composed output, excluded from
    capture) is where the camera is placed exactly.
  - The camera is not mirrored by default; mirroring is a toggle. The preview always matches the
    output.
  - The camera session opens whenever a camera is selected and the recorder panel or a recording
    is active, so the bubble can be set up before recording.
  - M2 is built by one agent, package by package (docs/M2_PLAN.md §4), not a multi-agent workflow.
- **Consequences:** an app-level camera hub feeds the bubble, the stage preview and the recording
  from one device session (M2_PLAN §3.1).

## ADR-042: M2 camera implementation: geometry, shared camera, live frames, keyframes

- **Status:** Accepted (M2 build, 2026-11-20).
- **Context:** M2 needs the camera in the bubble, the stage preview, the panel still and the export,
  all pixel-consistent (SPEC "what you see is what you get"), plus keyframes while recording.
- **Decision:**
  - **Geometry** (`sc_geometry::camera`, mirrored in ui/src/lib/geometry.ts with one shared case
    table): `size_norm` is the shape's short side over the canvas short side; S/M/L = 0.18 / 0.26 /
    0.36; margin 0.03 of the short side for snapping and corner presets; zoom 1–4 from
    fill-the-shape; pan −1..1 inside the camera frame; corner radius as a fraction of half the
    short side (a circle is 1). The shape is always kept inside the canvas, so a position chosen
    for one frame shape is pulled in on another. Rounded = a rounded square.
  - **Compositor:** one camera layer (`sc_render::CameraLayer`, built by `camera_layer` for every
    consumer): rounded-rect signed distance in f32 quantized to 1/256 coverage, integer blending,
    an inner border and a soft shadow; the GPU blends by reading a copy of the canvas, so the CPU
    reference stays the golden (max difference 0 measured on the build Mac).
  - **Shared camera** (`sc_platform::SharedCamera`): one device session feeds the live preview and
    a recording, which attaches through the ordinary `CameraSource` trait (the record crate is
    unchanged). The app opens it while the panel is shown or a recording is on.
  - **Live frames:** the bubble and stage get compositor frames over `sc://live/<name>?after=<id>`
    (long poll, latest wins, raw premultiplied RGBA) drawn with WebGL2 — spike 2 mode B, ADR-007.
    The stage refreshes the source by snapshot twice a second; the camera is live.
  - **Keyframes:** `Session::camera_key` stamps the current recording time; the journal gets them
    in `camera_keys` batches at least every 200 ms (each append fsyncs); finalize and recovery
    write `camera_layout`. The app sends drags at most 30 times a second plus the final position.
- **Consequences:** a crash loses at most 0.2 s of camera motion. Keyframes are not editable until
  the M3 editor.
- **Update 2026-11-20 (CPU cut before the M2 hands-on):**
  - Live frames carry a format code in the header's fourth word: the Preview gets I420 (BT.709
    limited, what the encoder gets, 3/8 of the RGBA bytes), converted in its WebGL2 shader.
  - The renderer draws a frame only when the camera frame, camera key, background, source
    snapshot or window size changed; the snapshot refreshes once a second.
  - Camera frames that are IOSurface-backed `CVPixelBuffer`s (live camera, decoded camera track)
    are read in place through `CVMetalTextureCache` as `R8Uint` + `Rg8Uint` textures, so the M3
    import (SPEC "Frames into wgpu") is in use for the camera; output is bit-identical to the
    upload.
  - Measured (release, camera at about 25 fps): 29.5% of one core for the app plus its WebKit
    processes, against the 15% budget; 4.5% without a camera. About 5 points of that is macOS's own
    camera pipeline inside the app's process.
  - Superseded on macOS the same day by the native layer (ADR-007 update 2026-11-20): about 18%.
- **Update 2026-11-20 (review fixes before the owner's second hands-on):**
  - **Keyframe easing is decided when a key is recorded** (M2_PLAN §3.6): a key that arrives more
    than 100 ms after the previous one is a `Step` (the camera holds its place until then and
    jumps), a key within a drag (sent about every 33 ms) stays `Linear` (the motion is replayed).
    Keys are timed when the app sends them, not when the session's control thread gets to them.
    Before this, every key was `Linear`, so the export slid the camera across each idle stretch.
  - The end of a drag is always sent as a key (it was sometimes dropped by the 30 Hz throttle).
  - A camera attachment detaches when dropped, so a recording that fails to start no longer
    leaves the shared camera "recording"; a recording camera that fails to open gives the preview
    its camera back; an unplugged camera is closed (`DeviceLost`) and reopened when the devices
    change.
  - The export holds the camera's first frame until its first sample (frame 0 had no camera).
  - Settings are written under one lock; the app keeps `bar_at`/`preview_at` itself (the panel's
    copy no longer overwrites them) and announces changes in save order. The Preview's position
    is saved off the main thread once the window comes to rest, and the automatic first
    placement is not saved as the user's.
  - The panel tells the app it is closing when it hides itself to record, so the camera and the
    Preview turn off after that recording; the panel's still uses the camera key it shows.
  - Picking Rounded gives the camera rounded corners (it kept the circle's radius 0).

## ADR-043: The Preview window replaces the floating camera bubble

- **Status:** Accepted (owner's M2 hands-on, 2026-11-20: "Having the camera bubble as its own
  preview and the preview window w/ camera placement is confusing. The preview window is better.")
- **Decision:** there is no floating camera bubble on screen. One Preview window (the former stage)
  shows the composed output for every source and frame shape and is where the camera is placed,
  sized and reframed. It opens with the recorder panel and stays during a recording, with or
  without a camera; "Show the Preview window" in the panel (or its close button) turns it off; it
  remembers where it was moved. It is excluded from capture like every app window.
- **Consequences:** "the bubble matches the output" (SPEC) is met by showing the output itself.
  The bubble window, its renderer, `bubble_drag`/`bubble_state` and `OverlayRole::Bubble` are
  removed; `bubble_shown` in settings is read as `preview_shown`.

## ADR-044: A macOS look for every window

- **Status:** Accepted (owner 2026-11-20: "make the UI look better… more like a Mac tool-level UI
  in terms of refinement, fit and finish").
- **Decision:**
  - One design system in `ui/src/app.css`:
    - macOS semantic colours for light and dark, and the system accent colour (`AccentColor`) with
      white text on it;
    - controls drawn at AppKit sizes: push buttons, segmented controls, popup buttons with the
      blue chevron box, switches, checkboxes, sliders and search fields;
    - System Settings-style grouped forms (`.group` / `.grow`).
  - A small set of SF Symbols-style line icons (`ui/src/components/Icon.svelte`, inline SVG; no
    icon font or new dependency).
  - The panel, Saved, Permissions and switcher windows are laid out as grouped forms and dialogs:
    - the panel ends in a footer with the chosen source and a red Record button;
    - Saved and Permissions hide their window titles (`hiddenTitle`), since their pages carry the
      header.
  - Native materials where windows float: `sc_capture_macos::material` puts an
    `NSVisualEffectView` under the transparent webview:
    - the HUD material (always dark) behind the control bar, as a rounded pill;
    - the popover material behind the source switcher.

    It makes those windows non-opaque through public AppKit API; Tauri's `macOSPrivateApi` stays
    off (ADR-026).
  - The panel, Saved, Permissions and Preview windows keep the standard title bar.
- **Alternatives:** a component library (new dependency, still not native); Tauri's
  `windowEffects` (needs `transparent` windows); real AppKit controls (a rewrite of the UI).
- **Consequences:**
  - The browser mock shows a solid stand-in for the materials (`:root[data-native]` marks the app).
  - MANUAL_TEST uses the new labels: Region…, Click a Window, System…, Allow…, Show in Finder,
    Export Video.
  - Windows and Linux get the same CSS and no native material.

## ADR-045: M3 editor: edit model, playback, preview and export of edits
- **Status:** Accepted by the agent on 2026-11-21 under the owner's instruction "Build the rest of
  it out. I'll test when i get a chance." (no ★ stop between M3 and M7). Open to change at the
  owner's review.
- **Decision:**
  - **Edit model** (`sc_core::edit`): every edit is a pure function from one document (EDL, text,
    camera layout, audio mix, output canvas) to the next. Undo/redo keeps whole-document snapshots
    (a few KB each, unlimited); a slider or handle drag passes a coalesce key so it is one undo
    step. Edits that would empty the timeline are refused. Text moves with ripple edits: deleted
    ranges remove the text inside them and cut text across their edges; insertions shift text that
    starts at or after the insertion point; speed changes rescale text inside the clip.
  - **Seeking:** `Decoder::open_video_at` / `open_audio_at`. On macOS an AVAssetReader time range
    starting at the seek time; tested to start on the frame shown at that time even across a
    2.7 s gap with no frames, and AAC continues sample-for-sample (max difference < 0.01).
  - **New crate `player`** (`sc_player`): `TimelineAudio` (all audio tracks through the clips,
    per-track gain and mute, clip mute, pitch-kept speed with Signalsmith Stretch, a 5 ms
    raised-cosine fade on both sides of every cut that is not a continuation), `TimelineVideo`
    (the screen frame, camera frame and placement at any timeline time) and, with the `output`
    feature, playback through cpal. The editor preview, thumbnails and every export use the same
    two types, so the preview and the export agree.
  - **Playback clock** (ADR-025 as built): the frames the output device has played, minus the
    device's reported latency, plus the time since the last callback. Without an output device, a
    wall clock. Video picks the frame for that time; audio runs 250 ms ahead in a ring buffer.
  - **Editor window:** a normal (not panel) window, excluded from captures like every window of
    ours (`OverlayRole::Editor`). The app turns into a regular Dock app while it is open and back
    into a menu-bar app when it closes (not under the driver). The preview is drawn by the
    compositor into the shared native layer (`sink.rs`, the Preview window's ADR-007 path) at the
    preview's rectangle in the page; elsewhere webview frames.
  - **One `editor` command** with an `action` (open, state, edit, undo, redo, copy, cut, paste,
    play, pause, seek, rect, export, close, background_image) instead of 15 commands.
  - **Autosave:** project.json is rewritten 400 ms after the last edit, and on close, export and
    when another project opens.
  - **Thumbnails and waveform** are made in the background and stored in the project's `thumbs/`
    folder (SPEC: the project folder holds thumbnails), indexed by recording time so no edit makes
    them stale. Thumbnails: one per second, or fewer for long recordings (at most 400), made
    coarse-to-fine. Waveform: one byte per 10 ms, the loudest sample over the audio tracks on a
    square-root scale. Served as `sc://thumb/<step>/<n>.png` and `sc://peaks/v1`. Driver runs
    delete `thumbs/` with the media.
  - **After recording** the editor opens by default; a panel setting ("When Recording Stops: Open
    Editor / Show Summary") brings back the Saved window. The tray gains "Edit Last Recording";
    the Saved window an "Edit…" button.
  - **Export of edits:** the quick export (x264 MP4) renders and mixes the edited timeline. The
    full export dialog is M5.
  - **Shortcuts:** Space play/pause; K pause, L play, J back 2 s (no reverse playback); ←/→ one
    frame, ⇧←/⇧→ one second; ↑/↓ previous/next cut; S split; I/O range; ⌫ delete (ripple); ⌘X/C/V
    cut/copy/paste at the playhead; ⌘D duplicate; ⌘Z/⇧⌘Z undo/redo; ⌘A select all clips; ⌘+/⌘−
    or ⌘-scroll zoom; Shift-drag a range.
- **Dependencies added** (all in the SPEC tech stack): `cpal` 0.18.2 (Apache-2.0),
  `signalsmith-stretch` 0.1.3 (MIT; its C++ library is MIT; builds with `cc` and `bindgen`, which
  CI already has for Skia). Linux CI installs `libasound2-dev`. `rubato` was not needed: the
  decoders resample.
- **Not built / limits:** reverse shuttle (J jumps back); trimming shows the new length while
  dragging but the preview frame only after release; the waveform is one combined lane, not one
  per track; editor open time was measured only on short recordings.

## ADR-046: M4 text overlays as built
- **Status:** Accepted by the agent on 2026-11-21 under the owner's "Build the rest of it out"
  (no ★ stop); open to change at the owner's review.
- **Decision:**
  - **Fonts:** the ADR-020 final list (13 families, 20 files, Noto Color Emoji COLRv1) is
    committed in `assets/fonts` with license files (11 MB) and bundled in `Resources/fonts`.
    Weights are variable-font instances; static families pick the nearest face; an italic falls
    back to upright when a family has none. Installed families come through fontdb. Font fallback
    is off (deterministic output); missing characters are counted and the Text tab warns.
  - **Layout:** Skia paragraphs in 1080 units (1080 = the canvas's short side), wrapped at 90% of
    the canvas width, rasterized at the output scale times the item's scale, so text is crisp at
    any export size. The box layer and the text layer are separate images; reveals copy text tiles
    over the full box.
  - **Styles:** solid or two-stop linear gradient fill, outline, drop shadow, glow (two blurred
    strokes), per-line or merged (TikTok) boxes (the Inverted preset is white text on a coloured
    merged box; an `inverted` box saved by early builds draws as merged, with the text and box
    colours the controls show), uppercase, opacity, alignment, line height, letter spacing (1080 units).
  - **Animations** (pure functions of the time into the item, so every fps samples the same
    curve): in fade, pop, slide ×4, typewriter, word by word, bounce; out fade, pop, slide ×4;
    loops pulse, wiggle, float; each in or out may last the whole item, and when the two together
    are longer both shrink in proportion so the in ends where the out starts; easings linear, ease in/out,
    ease in and out, overshoot.
  - **Compositing:** `TextLayer` (premultiplied image + affine + opacity) in the compositor, drawn
    after the camera by a WGSL pass with integer bilinear sampling and blending, mirrored by the
    CPU reference. GPU vs CPU max difference 2 (f32 coordinate maths may differ by one 1/256 step).
  - **UI:** Text tab, ten presets (Classic, Outline, Box, Inverted, Neon, Headline, Typewriter,
    Handwritten, Elegant, Marker), six recent styles (per-viewer local storage), the macOS
    eyedropper (`NSColorSampler`; elsewhere hidden), direct manipulation on the preview with
    centre/thirds/5% margin guides and 0/±15/±90° rotation snaps, and typing on the preview through
    a transparent text area that uses the bundled fonts served as `sc://font/<file>`.
- **Limits:** RTL and complex scripts untested; inline typing shows the browser's caret over
  Skia's glyphs, so the caret can sit a little off on fonts the page has to substitute (system
  fonts); per-character colours are not supported.

## ADR-047: M5 export as built
- **Status:** Accepted by the agent on 2026-11-21 under the owner's "Build the rest of it out"
  (no ★ stop); open to change at the owner's review.
- **Decision:**
  - **Settings** (`sc_export::settings`): format (MP4, WebM, GIF, MOV), video and audio codec
    chosen separately within the container (CODEC_MATRIX §2.4), encoder Best or Fast, quality
    Small / Balanced / High / Custom (CRF or kbps), fps from the per-format list, size (Original,
    a height class, a typed width or height, or a long side), upscale off by default, GIF settings
    (gifski quality, motion quality, lossy; palette colours and dither; loop forever / once / N),
    output folder and a file name template (`{title}`, `{date}`, `{time}`, `{size}`, `{fps}`, `{format}`).
    `normalized()` repairs a codec pair the container cannot hold; `less_compatible()` names the
    choices the UI labels.
  - **FPS:** the effective fps is the largest list value not above min(chosen, recording fps)
    with a 0.5 fps tolerance (Kap's rule), so a 30 fps recording never exports at 60.
  - **Recipes** (`sc_export::encode`): every video recipe tags BT.709 through `setparams` and the
    output flags; VP8 uses BT.601 (ADR-029); HEVC is tagged `hvc1`; MP4 and MOV get `+faststart`;
    ProRes is `yuv422p10le`. Custom kbps uses `-b:v`/`-maxrate` with a 2× buffer.
  - **GIF:** gifski reads Y4M on stdin. Palette mode runs two passes over the rendered frames:
    pass 1 writes a 16×16 raw RGB32 palette (the helper has no PNG decoder), pass 2 maps the frames
    onto it, so ffmpeg never buffers the whole clip (the single-pass graph needed about 1.9 GB per
    minute, CODEC_MATRIX §2.5). Frame delays alternate so the total length stays exact.
  - **Probe:** probe v1 records which encoders open on this machine (`lavfi` test pattern and
    tone); the export sheet only offers those. A probe cached before this field existed is redone.
  - **Sheet** (`app/src/exports.rs`, `ExportSheet.svelte`): settings remembered per format and
    the last format; named presets; an estimate (size range, time, output size, warnings for less
    compatible choices and the 4096 px hardware H.264 limit) refreshed as settings change;
    progress and Cancel in the editor toolbar; then Show in Finder, Copy (the file on the
    pasteboard) and Open.
- **Verified:** `export_formats` exports every offered combination and checks codec, size, frame
  count, duration, audio codec, `hvc1`, colour tags and the file extension; GIF frame delays at
  10, 15 and 25 fps from both GIF modes. `export_quality`: on a text-heavy clip x264 Best scored
  SSIM 0.9365 at 134 KB against VideoToolbox Fast 0.9341 at 233 KB. Live driver flow 17 exports
  MP4, a 240p GIF and a VP9 + Opus WebM from the editor.
- **Limits:** playback in Chrome, Firefox and VLC is still a manual check (MANUAL_TEST §10e);
  animated WebP/APNG (nice-to-have) are not offered; Windows and Linux helper builds come in M6.


## ADR-048: M6 Windows and Linux backends, helper tracks, our own helpers, packaging, self-test
- **Status:** Accepted by the agent on 2026-11-21 under the owner's "Build the rest of it out"
  (no ★ stop). **Needs the owner's OK** on the two architecture changes marked ⚑ below, which
  depart from the SPEC's media table.
- **Decision:**
  - ⚑ **Raw tracks on Windows and Linux go through the FFmpeg helper process**
    (`crates/tracks`), not Media Foundation MFTs or the LGPL FFmpeg libraries in-process. Video
    is written at a constant rate: a frame lands in the slot nearest its time and the previous
    image fills skipped slots, so frame `k` is at `k / fps` and readers need no index. Matroska
    with clusters of at most 1 s, flushed as written: a killed app leaves the helper to read EOF
    and finish the file; a killed helper leaves a file readable up to its last cluster (tested).
    The encoder is the first that opens on this machine: NVENC, QSV, AMF or Media Foundation
    (hardware only) on Windows, VAAPI or NVENC on Linux, else x264 (`veryfast`, `ultrafast`
    above 1440p). Audio is AAC. Reading back also goes through the helper (NV12 frames, f32 WAV),
    with `-hwaccel auto` and input seeking. Why: one code path for both OSes that can be tested
    on every OS (it passes on macOS with VideoToolbox and x264, on Linux in CI and Docker), no
    LGPL libraries to ship and load, and the hardware encoders still used through the helper.
    Cost: frames cross a pipe (NV12, about 370 MB/s at 4K30), and the same paths stay as
    capture → NV12 copies on the CPU.
  - **Windows** (`crates/capture-windows`): Windows.Graphics.Capture for displays, windows,
    regions and app crops (the crop is copied out of the frame on the GPU, then mapped and
    converted to NV12 on 4 threads; a resized window letterboxes into its first size), Media
    Foundation source readers for cameras (NV12, decoding MJPEG through MF), WASAPI mic and
    loopback system audio through cpal, `WDA_EXCLUDEFROMCAPTURE` on every app window, the QPC
    clock, `IFileOpenDialog`, `CF_HDROP` copy and Recycle Bin. Permissions read the privacy
    ConsentStore; Windows has no prompt API for desktop apps.
  - ⚑ **Linux** (`crates/capture-linux`): screens and windows come only from the
    xdg-desktop-portal ScreenCast picker (the app's System… button and a single "Choose Screen or
    Window…" button in the panel); frames arrive over PipeWire (BGRx/RGBx shared memory). The app
    hides its own windows while recording (exclusion `AutoHide`). Cameras through V4L2 (NV12 or
    YUYV; MJPEG-only modes are not offered yet). Mic and system audio through cpal's PipeWire host
    (system audio is a sink capture). The portal FileChooser and OpenDirectory, `gio`/freedesktop
    Trash. Raw tracks use x264 until a VAAPI helper is safe (VAAPI would make the static helper
    need libva to start at all).
  - **Shared** (`crates/capture-common`): cpal audio for both OSes and a polling device watcher.
  - **Helpers:** `third_party/ffmpeg/build-linux.sh` builds the Linux helper natively and the
    Windows helper with mingw-w64, from the same pinned sources as macOS, `--disable-network`,
    checking that only system libraries are linked (Linux: glibc family; Windows: KERNEL32,
    USER32, ADVAPI32, SHELL32, ole32, bcrypt, msvcrt). This settles LICENSES §3.3's networking
    question without BtbN builds. gifski is built for both. `scripts/stage-helpers.sh` stages
    helpers and every license text for the bundle.
  - **Packaging** (`.github/workflows/package.yml`): helpers per OS (cached), a source archive of
    the GPL/AGPL helpers' pinned sources and build scripts, then `.dmg`, NSIS `.exe` + `.msi`, and
    `.deb` + `.AppImage`, each with the helpers and the `licenses` resource folder. The Windows and
    Linux jobs first run the helper-track round trip with the built helper.
  - **Self-test** (`crates/diagnostics`, `simple-capture --self-test`, Diagnostics window): what
    the machine offers (capture APIs, permissions, devices, helpers and their network status,
    encoders, a recording-encoder benchmark), a synthetic record → cut + text → MP4 and GIF
    export, and 2 s of the main display recorded, decoded and exported when the screen grant is
    already there (it never asks; Linux skips it because the portal would ask). The report goes
    to the app data folder with the home folder redacted and holds no recordings.
- **Verified:** Windows code type-checks from macOS (cross `cargo clippy`) and builds and runs
  its tests on GitHub's Windows runner; Linux builds and runs its tests on Ubuntu (CI) and in
  `tools/linux-dev` (PipeWire consumer: 36 frames in 2 s from a GStreamer source, converted
  correctly). The self-test passes 7/7 on this Mac from the CLI and from the app.
- **Not verified:** any real Windows or Linux desktop (no machine here). The portal start never
  reached frames in the headless test session (xdg-desktop-portal-wlr could not read a format
  from wlr_screencopy on headless sway); the PipeWire side it hands over to is tested.

## ADR-049: M7 hardening and polish as built
- **Status:** Accepted by the agent on 2026-11-21 under the owner's "Build the rest of it out";
  open to change at the owner's review.
- **Decision:**
  - **Pause and resume:** while paused, the recorder's sink drops every frame and buffer, so the
    raw tracks hold the last frame and silence over the pause (the file clocks keep running).
    Pauses are journaled; the finished project lists them and starts with clips that leave the
    paused spans out, so the editor and every export skip them, and the person can still drag a
    paused stretch back in. Recording time is host time minus start, pauses included: tracks,
    segments, camera keys and the EDL share one clock (`ProjectV1::duration_ns` no longer
    subtracts pauses; nothing recorded before had pauses). A pause's silence is not reported as
    an audio gap. Recovery cuts pauses the same way.
  - **Recording bar:** Pause/Resume, Restart (discard this take, start again with the same
    request, after a confirmation), Stop, Discard; a 3-2-1 countdown before the start (setting:
    none, 3, 5 or 10 s; Escape or Cancel); optional frame rate, drops and drift. The timer and
    the tray title leave paused time out; the tray has Pause Recording.
  - **Shortcuts** (global): ⌥⇧R start/stop, ⌥⇧P pause/resume, ⌥⇧S switch source, ⌥⇧C camera
    on/off from now on, ⌥⇧O open the recorder. Not configurable yet.
  - **Library window:** every recording newest first, with a poster (the composed first second,
    rendered on demand and cached in the project's thumbs folder), date, length and size; Edit,
    Export (opens the editor's export sheet), Show in Finder/Explorer/Files, Move to Trash after a
    confirmation. Deleting always goes to the Trash or Recycle Bin, never straight to deletion.
  - **When Recording Stops** can also export with the export sheet's last settings. An opt-in
    setting (off by default, per the SPEC) moves the raw recording to the Trash after an export
    made from the summary or right after recording; editor exports never do.
  - **About window:** version, the no-network statement, and the license texts of the app, the
    FFmpeg and gifski helpers (with every library inside them), the fonts and the Rust crates.
    **Diagnostics window:** runs the self-test (ADR-048) and offers its report.
  - **Microphone level** in the recorder panel while it is open and nothing records.
- **Already in place from M1–M2 and kept:** crash recovery at launch with the recovered notice
  in the panel (now also a Recovered/Damaged badge in the Library), the low-disk notice and the
  automatic stop when the disk fills, device hot-plug notices and fallbacks.
- **Not done:** customizable shortcuts; a separate performance pass beyond the M2 CPU work (the
  30-minute soak numbers in STATUS stand); per-OS onboarding text for Windows and Linux beyond
  what the permission screens already say.

## ADR-050: Owner requests after M7 (record modes, rename, silences, blur, shortcuts, built-in media)

- **Status:** accepted (owner, 2026-11-21). Windows and Linux media parts are **experimental** until the
  owner has tried them on his own machines.
- **Record modes:** Screen, Screen + Camera and Camera Only. A camera can be the main picture
  (`SourceSpec::Camera`), recorded as a screen segment, so camera-only takes and switches between
  a screen and the camera stay one recording; the corner camera hides while the camera is the
  main picture.
- **Rename:** Library, editor title and summary. The project folder follows the title and keeps
  its date; while the editor has it open, the folder moves when the editor closes. Quitting now
  saves and closes the editor.
- **Library tidy-up:** sort (newest, oldest, longest, largest, name), Finder-style multi-select,
  Move N to Trash.
- **Remove Silences:** loudness of the heard tracks (muted ones ignored) per 10 ms; pauses
  quieter than a level for at least 0.5/1/2 s keep 150 ms each side, leading and trailing quiet go
  whole; the level starts a third of the way from room tone to speech. One undoable
  `delete_ranges` edit.
- **Blur and black boxes:** spans in recording time, like camera keyframes, so a box stays on the
  content it hides through every cut, move, paste, duplicate and speed change (timeline-time boxes
  let pasted or moved footage escape the blur); placed as fractions of the screen picture so they
  follow the content through frame changes; at most 8 at once. The renderer mosaics (cells a
  twelfth of the box, at least a sixtieth of the picture) or blacks out the covered texels between
  the prefilter and the composite, identical on GPU and CPU; the camera and text stay on top.
- **Customizable shortcuts:** each global shortcut takes new keys from the recorder panel; keys
  need ⌘, ⌃ or ⌥; clashes (between actions or with other apps) show next to the shortcut.
- **Windows tracks (experimental):** Media Foundation in process: H.264 (hardware encoder when present,
  1 s GOP, no B-frames) and AAC into fragmented MP4 through a sink writer, read with a source
  reader that counts times from the first frame and uses the decoder's row pitch. Pictures over
  4096 px and audio at rates other than 44.1/48 kHz go to the helper. `.mkv` tracks from older
  recordings, and anything Media Foundation cannot open, still go through the helper;
  `SC_MEDIA=helper` or a system without Media Foundation records with the helper.
- **Linux screen track (experimental):** GStreamer in process (WebKitGTK already links it, so no new
  runtime dependency): VA-API, NVENC or OpenH264 into the same Matroska the helper writes, so
  reading, probing, recovery and audio stay with the helper. x264enc is never picked by the app
  (GPL stays in the helper); with no such encoder, or `SC_MEDIA=helper`, the helper records as
  before.
- **NVENC in the helpers:** the Linux and Windows FFmpeg helpers gain `h264_nvenc` and
  `hevc_nvenc` (nv-codec-headers 11.1 line, 11.1.5.4 since 2026-11-24, MIT, header only; the driver loads at run time, so
  no new link dependency and drivers 470+ work). The helper's encoder probe already tries them
  first, so Fast exports and helper-written tracks use an NVIDIA GPU when there is one.

## ADR-051: Separate screen and camera tracks, linked by default

- **Context:** the owner wants the editor to show the screen (with system audio) and the camera
  (with the microphone) as their own tracks, locked together by default but separable with a
  click, so the camera or the screen can be cut out of some parts or moved on its own.
- **Decision:** the project keeps `edl` as the screen track and the timeline's length. An
  optional `camera_edl` holds the camera's own clips; while it is absent the camera and the mic
  follow `edl` exactly as before, so old projects and the default experience do not change.
  Unlinking copies the screen's clips into `camera_edl` (new ids). A clip gains `hidden`: a gap
  that keeps its length and shows and plays nothing, which is how one track keeps its place when
  something is removed from the other.
- **Edits once unlinked:** deleting a clip leaves a gap; deleting a camera gap closes it up;
  deleting a screen gap takes its time out of every track (the screen track sets the length).
  Trims stop at the neighbouring clips instead of rippling, a dragged clip slides along its track
  (`slide_clip`), Split can target one track, a range delete still cuts every track, and a paste
  puts a gap of the same length on the other track. Linking again drops `camera_edl` and closes
  the screen's gaps; it is one undoable edit.
- **Playback and export:** the picture comes from `edl` and the camera from its own clips; where
  the screen has a gap the camera fills the frame. Audio plays in two lanes, system audio through
  `edl` and the mic through `camera_edl`, each with its own cut fades and speed. Camera keyframes
  stay in recording time, so a moved camera clip keeps its placement. Remove Silences cuts only
  where both tracks are quiet.
- **Waveforms:** the peaks cache gains one file per audio kind, so each lane draws its own sound.

## ADR-052: iPhone and iPad screens as a source (macOS)

- **Context:** the owner wants to record an iPhone's screen, wired and wireless. Android would be
  welcome later; it needs scrcpy and adb as helpers and is not part of this.
- **Wired:** the app sets CoreMediaIO's `kCMIOHardwarePropertyAllowScreenCaptureDevices` (what
  QuickTime does), so a plugged-in, unlocked, trusting iPhone or iPad appears as an external
  muxed AVCaptureDevice a moment later. It is listed with the cameras under the hint `screen`;
  the UI moves such devices out of every camera menu into the panel's iPhone tab. The new
  `SourceSpec::Device` records it as the main picture at its own size and shape, through a
  second shared device feed (`Platform::device_screens`) so the Mac's camera can still be the
  corner camera at the same time. The project describes the segment like a camera source.
  CoreMediaIO links as a system framework; no new crate.
- **Wireless:** through iPhone Mirroring (macOS 15+): its window is an ordinary window source,
  listed in the iPhone tab with a button that opens the app. AVFoundation cannot record an
  iPhone's screen over Wi-Fi; the phone camera and microphone that apps like Slack use wirelessly
  are Continuity Camera, which the camera and microphone menus already offer.
- **Not yet:** the phone's own sound over USB (the muxed device carries it) is not recorded; with
  iPhone Mirroring, the phone's sound plays on the Mac and system audio records it.
- **Update 2026-11-23 (tested with the owner's iPhone):** recording over USB works: the phone's
  full screen (1206 × 2622 portrait) with the Mac's camera in the corner, first frame about 2 s
  after the start. Before that every app, QuickTime included, got nothing: the system log showed
  macOS's `iOSScreenCaptureAssistant` (running for five days) failing every start with "no such
  device" for the phone's USB capture interface. Restarting that helper (`sudo killall
  iOSScreenCaptureAssistant`, or restarting the Mac) fixed it. A device source now waits up to
  10 s for its first picture and, if none comes, says to unlock the phone or restart the Mac.
  CoreMediaIO also offers wireless screen devices (`kCMIOHardwarePropertyAllowWirelessScreenCaptureDevices`);
  the owner's phone was not offered that way (only an Apple TV), so wireless stays with iPhone
  Mirroring.
- **Update 2026-11-24 (the phone's sound):** the device screen's capture session also gets an
  audio output, in the device's own format (48 kHz stereo on the owner's iPhone), when the device
  offers one, and its sound reaches the
  recorder through the shared device feed as a new track kind, `device_audio` (file
  `tracks/device_audio.mov`), opened when the recording starts on a device screen. It mixes,
  mutes and plays like system audio: on the screen's lane when the camera is unlinked, in the
  "system" waveform, in silence removal and in exports. A device that sends no sound leaves no
  track. A recording that switches to the phone later in the take has no phone sound (the track
  exists only when the take starts on the phone). Tested live with the owner's iPhone: taking
  the sound moves it from the phone to the Mac, and iOS pauses whatever was playing, so the
  track is silent until play is pressed again (then about -20 dBFS from a YouTube video, also in
  the export). Copy-protected apps (Apple Music) send silence to every recorder, QuickTime
  included. The iPhone tab says both.

## ADR-053: Simple Balance branding (logo, menu bar icon, green accent)

- **Context:** the owner wants Simple Capture to look like a sibling of Simple Balance: a simple
  logo where the S is worked into a familiar indicator for what the app does (Simple Balance's S
  becomes a $ in a coin), and its green rather than the system's blue accent. The plain red
  record button identified nothing, and neither did the menu bar's record mark.
- **Logo:** Simple Balance's rounded tile and gradient (#257a59 → #0d4b34) with the same white
  2-unit line drawing on a 24-unit grid: a camera viewfinder (corner brackets) holding Simple
  Balance's S, with a red REC dot in the top-right corner. Sources in `assets/brand/`
  (`app-icon.svg` on the macOS 824/1024 grid, `mark.svg` for in-app use, the menu bar glyphs);
  `app/icons/` is generated from `app/icons/source.png` with `tauri icon`.
- **Menu bar:** the same glyph as a template image while idle; drawn in red while recording.
- **Colour:** the accent is Simple Balance's green (#176b4b light; #1c7c58 fills and #58c795 text
  in dark, `--accent-ink`), no longer the system accent; status green follows it. Red stays for
  recording, stopping and destructive actions. Neutral surfaces stay macOS greys (ADR-044).

## ADR-054: Fit or Fill per recorded section

- **Context:** a recording that switches sources mixes shapes; one Fit/Fill choice for the whole
  video crops one source's sides or leaves bands around another.
- **Decision:** each screen segment (a section between source switches) can override the canvas
  fit in `output.segment_framing` (reserved for this since M1): Fit, or Fill with a crop focus
  (fractions of that picture, 0.5/0.5 is centred). The editor's Frame tab offers Default / Fit /
  Fill and Keep sliders for the section under the playhead (`set_segment_framing`, undoable).
  The player, editor preview, blur boxes, posters and every export use it; the recorder's live
  Preview keeps the canvas default.

## ADR-055: Our own click highlights where the system cannot draw them

- **Context:** ScreenCaptureKit draws clicks only on macOS 15+; macOS 14, Windows and Linux had
  none (`cursor.jsonl` was deferred to M7, ADR-018 item 7).
- **Decision:** with Highlight clicks on and no system drawing, the recorder polls the pointer
  every 16 ms (CoreGraphics' combined session state on macOS, GetCursorPos/GetAsyncKeyState on
  Windows; no permission needed, no event tap) and writes `cursor.jsonl`: one line per change,
  `{"t": rec_ns, "x", "y": global points, "b": buttons}`. Each section stores where its picture
  was on screen at its start (`screen_pt`), and the project is marked `own_clicks`. The player
  maps every press of the last 0.45 s into the picture (through the section's Fit/Fill) and draws a
  fading yellow ring on top of the text, so preview, posters and exports match. Linux has no
  global pointer under Wayland, so it offers no click highlight.
- **Limits:** a window moved during its section keeps the place it had when the section began.


## ADR-056: Animated WebP and APNG export

- **Context:** SPEC lists animated WebP and APNG as nice-to-haves; the helper had no zlib (so no
  PNG encoder) and no libwebp.
- **Decision:** the FFmpeg helper adds zlib 1.4 and libwebp 1.6.0, both static, pinned and
  checksum-verified in `third_party/versions.toml`, with the `apng`, `png` and `libwebp_anim`
  encoders and the `apng` and `webp` muxers. Both formats behave like GIF in the sheet (no audio,
  GIF frame rates, 960 long side by default, the same Loop setting written as the plays count).
  Frames go to the encoders as RGB converted from BT.709 limited range, so libwebp's own
  conversion and PNG's RGB both see the right colours. WebP offers Small/Balanced/High (libwebp
  quality 60/75/90); APNG is lossless with mixed prediction. The format buttons stay disabled
  when the helper lacks the encoder.
- **Limits:** APNG files are large, and macOS Preview and Quick Look show only the first frame.
- **Update 2026-11-24:** the owner does not want APNG; the app offers WebP only (the helper
  keeps its APNG and PNG encoders, unused). The sheet's order is MP4, MOV, WebM, GIF, WebP.

## ADR-057: Mac App Store edition

- **Status:** Accepted (owner, 2026-11-24). Replaces the SPEC non-goal "App Store or notarized
  distribution"; the notarized DMG already shipped under ADR-003. **Partly superseded by ADR-058
  (2026-11-25):** the DMG is now the same sandboxed, LGPL-only app, so everything below about two
  editions, the cargo feature `mas`, the `.mas` entitlement file names and "what store users lose"
  now applies to every macOS build. Signing, the profile, automation, What's New and the
  owner-only steps stand.
- **Context:** the owner wants 0.1.0 on the Mac App Store as well as on GitHub Releases and the
  Homebrew tap. The DMG's contents can't go there as they are:
  1. **Licensing.** Its helpers are a GPL-2.0-or-later FFmpeg with x264 and x265, and an
     AGPL-3.0-or-later gifski that contains GPL-3.0-or-later libimagequant. The FSF holds that the
     App Store's usage rules add restrictions that GPLv2 §6 and GPLv3/AGPLv3 §10 forbid. GNU Go
     was pulled in 2010 and VLC for iOS in 2011 after a copyright holder complained, and VLC
     came back in 2013 only after libVLC moved to the LGPL. Any one copyright holder could have
     the app removed.
  2. **Sandbox.** The store requires the App Sandbox for the app and every executable inside it
     (guideline 2.4.5), and public APIs only (2.5.1).
  3. **Signing.** The store takes Apple Distribution signatures with a provisioning profile, not
     Developer ID.
- **Decision:**
  - **One version, one tag.** The store edition is built from the same `v*` tag as the GitHub and
    Homebrew release, with the same bundle ID `com.simplecapture.desktop` (ADR-001) and version,
    arm64 only, `LSMinimumSystemVersion` 14.0. CI sets the build number (`CFBundleVersion`),
    because every upload needs a new one.
  - **Sandboxed build behind the cargo feature `mas`** (superseded by ADR-058: the feature is
    gone and this code is the macOS build). The app crate's `mas` feature turns on
    the feature of the same name in the crates under it (today only `capture-macos`) and gates
    everything the sandbox or App Review needs done differently: for example security-scoped
    access to a chosen export folder, NSWorkspace instead of spawning `/usr/bin/open`, and no
    private `_setPreventsActivation:` selector. Without the feature the Developer ID build
    behaves exactly as before. The helpers are signed with only `app-sandbox` and `inherit`.
  - **Entitlements** (`app/macos/entitlements.mas.plist`, now `entitlements.appstore.plist`;
    ADR-058): the App Sandbox; camera and
    microphone (plus the hardened runtime's `audio-input`); Movies folder read/write, where
    recordings and default exports go; user-selected read/write with app-scoped bookmarks, so a
    chosen export folder stays usable after a relaunch; and `network.client`. The app makes no
    network connections. WKWebView, which draws every window, runs its WebContent and
    Networking XPC services under the host app's sandbox, and they need `network.client` even
    for local content such as Tauri's custom protocol, so the entitlement stays. App Privacy
    remains "Data Not Collected", and the review notes (`appstore/review.json`) explain the
    entitlement. No `device.usb`: iPhone and iPad capture goes through Core Media I/O's screen
    devices under `device.camera`.
  - **Found at launch.** A menu-bar app shows nothing when it starts, and App Review rejects an
    app the reviewer can't find (guideline 2.1). So the app, in every edition, opens the
    recorder panel on its first launch (no `settings.json` yet) and, on macOS, when it is opened
    again from Finder or Launchpad while running; other launches show only the menu-bar icon.
    The review notes say so.
  - **LGPL helpers, no gifski** (every macOS build since ADR-058). The store edition bundles
    `sc-ffmpeg` and `sc-ffprobe` built from the same pinned sources and script without `--enable-gpl`, x264 and x265, and without
    `--enable-version3`, so they are LGPL-2.1-or-later. VideoToolbox (H.264, HEVC, ProRes),
    SVT-AV1, libvpx, Opus, Vorbis and libwebp stay, so every format (MP4, MOV, WebM, GIF, WebP)
    remains. `sc-gifski` is left out. The store build doesn't come from the GitHub release page,
    so About → Licenses carries the source offer: the FFmpeg entry has a Source code button
    that opens the GitHub release of the same tag (`releases/tag/v<version>`), which holds the
    helper sources archive. Details: docs/LICENSES.md §3.4.
  - **What store users lose, and the fallbacks** (all Mac users since ADR-058). "Best" H.264 and HEVC (x264, x265) run on the
    VideoToolbox encoder instead, with Apple's software encoder at a bitrate from the quality
    preset for H.264 frames over 4096 px (`pick_video_encoder` in crates/export). A gifski GIF
    is made in palette mode instead (`gif_mode`). Default settings and Quick Export therefore
    work with either helper set, at less quality per byte than x264/x265. The SPEC's SSIM
    check of x264 against Fast applies to the Developer ID edition. Media keys can't be global
    shortcuts in the store edition: global-hotkey catches them with a CGEventTap, which needs
    Input Monitoring, so the Shortcuts settings refuse them there.
  - **Signing.** The app and helpers are signed with an Apple Distribution identity (team
    K9LZ5QLRFQ) and a Mac App Store provisioning profile embedded as
    `Contents/embedded.provisionprofile`; `productbuild` packs a `.pkg` signed with the Mac
    Installer Distribution identity ("3rd Party Mac Developer Installer").
  - **Automation.** `.github/workflows/app-store.yml` runs when a GitHub release is published
    (and by hand, with the tag as input): it builds the LGPL helpers and the `mas` app from the
    tag, signs, packs, uploads through the App Store Connect API (`scripts/asc/asc.py`), waits
    for processing, creates or reuses the App Store version, attaches the build, and submits
    for review. Every run also syncs the listing from `appstore/` (texts, URLs, screenshots,
    categories, age rating, review notes), so App Store Connect is never edited by hand for
    those; the first run makes the app free in every territory, and later runs leave price and
    availability alone. Its API key has the **App Manager** role, because the Developer role
    (the notarization key, `APPLE_API_KEY_*`) can upload but not submit. A temporary **Admin**
    key lets `scripts/appstore-setup.sh` register the bundle ID, create the distribution
    certificates and profile, store them as repository secrets and look up the app's ID; the
    owner revokes it afterwards and reruns the script with `--renew-certs` when the
    certificates expire.
  - **What's New** comes from the version's section of CHANGELOG.md (`## <version>`), so release
    notes are written once. CHANGELOG.md covers every edition, so the blocks about another one
    (Linux, Android, iOS, gifski, x264, x265, Windows the operating system) are left out, and
    the rest, as plain text, must pass `appstore/check.py` before the build (at most 4000
    characters; no prices, "free", "beta" or GitHub-build encoders). The first version sends
    none; for later ones a missing section fails the run instead of shipping stale text.
  - **Owner-only steps** (no API exists, or they are the owner's personal data or legal
    choices): create the app record (the API has no `POST /v1/apps`), App Privacy ("Data Not
    Collected"), agreements, EU DSA trader status, generating API keys, the App Review contact
    (typed once, or stored as `ASC_REVIEW_CONTACT_*` secrets), and the first TestFlight run
    that approves Screen Recording, Camera and Microphone. Steps in docs/RELEASING.md, "Mac App
    Store".
- **Consequences:**
  - Two macOS builds per release; the DMG and the Homebrew cask stay the full edition
    (superseded by ADR-058: both are the sandboxed app, signed differently). Both
    install `Simple Capture.app` with the same ID, so one replaces the other. Switching asks
    for the permissions again (different signatures), and the store edition keeps its settings
    in its sandbox container.
  - The LGPL is not risk-free on the store either: Bradley Kuhn argued that the store terms
    conflict with it just as with the GPL (LGPL-2.1 §10 also forbids further restrictions). In
    practice LGPL FFmpeg ships in many store apps without enforcement. Open option: a custom
    licence agreement in App Store Connect that leaves the LGPL rights intact.
  - Arm64 only: since June 2026 App Store Connect accepts Mac apps without Intel code when
    their minimum is macOS 13 or later. If the upload is still rejected (ITMS-90981), the
    fallback is a universal build.
  - wry sets two private WebKit keys by key-value coding (picture-in-picture and
    `drawsBackground`); low risk, and they can't be removed without patching wry.
  - Exports to a folder outside Movies are encoded in the recording's folder first and then
    moved there (copied when it is on another disk): the helper's inherited sandbox reaches
    Movies, a static entitlement, but not a folder granted at run time. Such an export needs
    free space on the Movies disk.
  - Without `_setPreventsActivation:`, clicking the floating bar or an overlay might activate
    the app and take focus from the app being recorded.
  - Unverified until the first TestFlight run (docs/MANUAL_TEST.md §10h): iPhone and iPad
    capture under the sandbox (it may need `com.apple.security.device.usb` after all), exports
    to a chosen folder after a relaunch, and the focus behaviour above.

## ADR-058: One Mac app: the DMG is the sandboxed App Store build

- **Status:** Accepted (owner, 2026-11-25). Supersedes the parts of ADR-057 that made the DMG and
  the Mac App Store two editions; updates ADR-013, ADR-014 and ADR-017 for macOS.
- **Context:** ADR-057 shipped two macOS builds from one tag: a Developer ID DMG with GPL FFmpeg
  (x264, x265) and gifski, and a sandboxed store build with LGPL FFmpeg and no gifski, chosen by
  the cargo feature `mas`. Two builds meant two sets of behaviour to test (sandbox paths, focus,
  export folders, encoder lists), two license sets and two answers to "which one do I have".
- **Decision:**
  - **One app.** The DMG, the Homebrew cask and the Mac App Store all ship the same sandboxed
    app. The cargo feature `mas` is gone: security-scoped export folders, NSWorkspace instead of
    `/usr/bin/open`, no private `_setPreventsActivation:` and the real-home recordings folder
    are simply the macOS code (`cfg(target_os = "macos")`).
  - **One helper set.** Every macOS build bundles only `sc-ffmpeg` and `sc-ffprobe`,
    LGPL-2.1-or-later (VideoToolbox H.264, HEVC and ProRes, `prores_ks`, SVT-AV1, libvpx, Opus,
    Vorbis, libwebp), and no gifski. `third_party/ffmpeg/build-macos.sh` builds LGPL by default
    into `third_party/out/macos-<arch>`; `SC_FFMPEG_LICENSE=gpl` builds into
    `out/macos-<arch>-gpl` for experiments, and `scripts/stage-helpers.sh` refuses it.
    `app/tauri.bundle.macos.conf.json` (the two helpers, the LGPL copyright line) is merged into
    every macOS build, and `scripts/ci/notices.sh --macos` / `--check-macos` make and check the
    one macOS license set.
  - **Only signing differs.** `scripts/macos-sign.sh` is the one signing path (helpers with
    `app/macos/helper.entitlements.plist`, app-sandbox and inherit; then the app; hardened
    runtime throughout).
    - DMG: Developer ID, secure timestamps, notarized and stapled, with
      `app/macos/entitlements.plist` (the sandbox set). Built by `scripts/local-bundle.sh --dmg`
      locally and `package.yml` in CI; checked by `scripts/mas-check.sh --dmg [--adhoc]`.
    - App Store: Apple Distribution, the provisioning profile, a `.pkg`, with
      `app/macos/entitlements.appstore.plist`: the same sandbox set plus
      `com.apple.application-identifier` and `com.apple.developer.team-identifier` (a Developer
      ID app with those and no profile would not launch). Built by `scripts/mas-build.sh`.
    - `scripts/mas-check.sh --entitlements` (in CI) asserts the two app files differ by exactly
      those two keys and the helper file is exactly app-sandbox + inherit.
  - **Mac exports.** H.264 and HEVC use VideoToolbox (Apple's software encoder above 4096 px for
    H.264), so "Best Quality" for H.264 and HEVC is unavailable on macOS; GIFs use palette mode;
    media keys can't be shortcuts. Windows and Linux (experimental) keep GPL FFmpeg with x264
    and x265, and gifski.
- **Consequences:**
  - One macOS build to test: docs/MANUAL_TEST.md §10h's sandbox rows apply to the DMG too, and
    can be run before any store upload.
  - The DMG keeps its settings, logs and self-test reports in the sandbox container
    (`~/Library/Containers/com.simplecapture.desktop/`); recordings stay in `~/Movies`.
  - DMG users lose x264/x265 "Best Quality" and gifski GIFs: less quality per byte at the same
    size. The SPEC's SSIM check of x264 against Fast applies to Windows and Linux; its test
    (`export_quality`) still runs on a Mac, against the unshipped GPL build named by
    `SC_FFMPEG` (`third_party/out/macos-arm64-gpl`), and skips without it.
  - The DMG and the store copy still replace each other (same bundle ID), and switching asks for
    the permissions again (different signatures).
  - The release's `simple-capture-helper-sources.tar.gz` still covers the GPL Windows and Linux
    helpers; for macOS it is the LGPL source offer About → Licenses links to.
  - Without `_setPreventsActivation:` in any build, the focus risk noted in ADR-057 applies to
    the DMG too (MANUAL_TEST AS7).

## ADR-059: The product name is simple-capture

- **Status:** Accepted (owner, 2026-11-27). Updates ADR-001's product name.
- **Context:** The App Store Connect record is named `simple-capture`. One name across the App
  Store, the DMG, Homebrew and the code avoids "which one is it".
- **Decision:** The product name is `simple-capture` everywhere a person sees it: the bundle
  (`simple-capture.app`), menus, window titles, About, permission prompts, installers
  (`simple-capture_<version>_aarch64.dmg`, `.deb`, `.AppImage`, `-setup.exe`) and the recordings
  folder (`Movies/simple-capture`, `Videos/simple-capture`). The bundle ID stays
  `com.simplecapture.desktop`, so permissions and the sandbox container carry over. The dev host
  (`Simple Capture Dev.app`) and the local signing certificate keep their names, since renaming
  either resets permission grants.
- **Consequences:** v0.1.0 was re-cut under the new name before anyone else installed it.
  Recordings made earlier stay in `Movies/Simple Capture`; move them by hand.

## ADR-060: Engine crates build for iOS

- **Status:** Accepted (2026-12-01, docs/IOS_PLAN.md task group D1).
- **Context:** The iPhone and iPad app (repo `simple-capture-ios`) links the engine crates through
  a git submodule. The compositor and the AVFoundation writers and readers were gated to macOS,
  and the writers and readers lived inside `capture-macos` next to ScreenCaptureKit and AppKit code
  that iOS does not have.
- **Evidence:** `cargo clippy --target aarch64-apple-ios` and `--target aarch64-apple-ios-sim`
  pass with `-D warnings` for geometry, core, platform, decode, render, record and av-apple;
  `just test-live simple-capture-capture-macos av_live` passes (5 of 5) after the move.
- **Decision:**
  - The cfg rule for code shared by both Apple platforms is
    `#[cfg(any(target_os = "macos", target_os = "ios"))]` (and its `not(...)` form), never
    `target_vendor = "apple"`. `crates/render` uses it everywhere it used `target_os = "macos"`,
    and its Metal dependency table follows. No code inside the gated blocks changed.
  - `capture-macos/src/av/{frames,pcm,reader,writer}.rs` and `capture-macos/src/util.rs` moved
    with `git mv` into the new crate `crates/av-apple` (`simple-capture-av-apple`, lib
    `sc_av_apple`), together with `DEFAULT_BITS_PER_PIXEL`, `MacWriterFactory`, `MacDecoder`,
    `decoder()` and `writers()`. `capture-macos` re-exports them (`pub(crate) use
    sc_av_apple::{frames, pcm, writer}`, `pub(crate) use sc_av_apple::util`), so its own paths
    and its tests are unchanged; `reader` is not re-exported because nothing in capture-macos
    names it. Items in the moved files became `pub`; `pcm::FLAG_SIGNED_INT` lost its `cfg(test)`
    because capture-macos's tests use it.
  - av-apple also depends on `objc2-io-surface` (default features): `objc2-core-video` enables
    the IOSurface bindings without `objc2-core-foundation`, which does not compile when av-apple
    is built on its own outside the workspace's feature unification.
  - CI: the macOS leg of the `fast` job installs the two iOS targets and runs
    `scripts/ci/ios-check.sh` (clippy on the crates above). The targets are not added to
    `rust-toolchain.toml`, which would install them on the Windows and Linux runners. The
    Skia-linked crates (text, player, export) are checked in the iOS repo's CI.
- **Alternatives:** `target_vendor = "apple"` (would also match tvOS, watchOS and visionOS);
  leaving the writers in capture-macos behind cfg branches (drags ScreenCaptureKit and AppKit into
  the iOS build).
- **Consequences:** Windows and Linux builds are unchanged (av-apple is empty there). New
  Apple-shared code goes into av-apple or behind the cfg rule above.

## ADR-061: Device link wire details the plan leaves open

- **Status:** Accepted (2026-12-01, docs/IOS_PLAN.md D4.1; the integrator renumbers this entry if
  another branch takes the number first).
- **Context:** G.5 fixes the device link's messages, framing, `rev` and the QR text, but leaves a
  few byte-level details open. Both apps link the same `SCLinkProtocol` codec, so the choices only
  need to be written down once.
- **Evidence:** `swift test --package-path apple/SimpleCaptureKit` (golden bytes for every G.5
  message, framing edge cases, the `rev` golden value computed independently in Python, path
  validation; from D4.2 the loopback tests, which also read the negotiated cipher suite
  `TLS_PSK_WITH_AES_128_GCM_SHA256` and version TLS 1.2 from the connection's metadata).
- **Decision:**
  - The encoder writes one JSON object with sorted keys and unescaped `/`, so equal messages give
    equal bytes; decoders accept any key order and ignore unknown keys. Nullable fields of
    `list_ok` (`rev`, `poster`) are written as explicit `null`; `error.re`, `error.min` and
    `error.max` are left out when absent.
  - Every reply carries `re`, including `get_end` (the plan lists it without fields beyond
    `sha256`). `pair_done` is one-way: no `id`, no reply; the Mac follows it with `bye{done}`.
  - Codes, `bye` reasons and project states decode unknown strings as-is, so a newer peer's value
    reaches the caller instead of failing the whole message.
  - QR text: base64url without padding (padding and an uppercase `mac_id` are accepted when
    parsing), secret exactly 32 bytes, name at most 256 UTF-8 bytes. The link key in `pair_ok` is
    standard base64.
  - Paths: besides G.5's rules (relative, `/`-separated, NFC compared scalar by scalar, no `..`,
    no empty segment) the Mac also rejects `.`-prefixed segments (never sent), backslashes,
    control characters and paths over 1024 bytes. `rev` lines sort by UTF-8 bytes. Transfer order
    is `tracks/**`, then every other file but `project.json` (for example `journal.jsonl`), then
    `project.json`, byte order within each group.
  - Transport (D4.2, `SCLink`): a connection takes the server's one session slot only after its
    TLS handshake finishes, so a Mac with a wrong key cannot hold the phone busy; a second
    handshaken connection gets `error busy` (no `re`) and is closed. The server closes a session
    that sends nothing for 45 s (the Mac pings every 10 s). Requests before `hello` get
    `bad_request`; a pairing-mode server answers only `hello`, `pair`, `pair_done`, `ping` and
    `bye`, and hands out the link key once. `LinkClient.pair` runs the caller's `persist` (the
    `peers.json` save) after `pair_ok` and before `pair_done`; if it throws, the Mac closes
    without `pair_done`, so the phone records nothing and a fresh QR code is needed. The Mac's
    ping goes out one `pingInterval` after the last frame either way, and the Mac answers a bad
    frame from the phone with `error unknown_type` or `too_large` before closing, as the phone
    does. `get` of `@poster` ignores `rev`. A `.part`
    folder's `.manifest.json` is `{"v":1,"rev","verified":[paths]}`; `LinkClient.pull` does G.5
    landing steps 1 to 4 and leaves step 5 (`import::land`) to the caller.
  - Tests and `sc-link-fixture` listen on 127.0.0.1 only (`requiredInterfaceType = .loopback`)
    and never advertise, so neither the Local Network prompt nor the application firewall's
    incoming-connection prompt can appear.
- **Alternatives:** Base64 with padding in the QR (longer code, `=` needs escaping in some
  scanners); making `pair_done` a request with a reply (one more round trip during pairing for no
  safety gain, since the phone saves nothing until it arrives).
- **Consequences:** The Rust side never parses link messages (only `sc-companion` does), so there
  is no second implementation to keep in step. A future protocol version bumps `proto`.

## ADR-062: Captions are text items; recognition per track in recording time

- **Status:** Accepted (2026-12-01, docs/IOS_PLAN.md D2.1 title, G.7; core in task D7.1).
- **Context:** The Mac (macOS 26) and the iPhone and iPad app (iOS 26) will both turn speech into
  captions with Apple's on-device `SpeechAnalyzer`. Both apps share the engine and the project
  format, and older Mac versions must still open a project that has captions. Recognition is slow
  compared with editing, and the timeline may cut, speed up, repeat or reorder the recording.
- **Evidence:** `ProjectV1::load` rejects an unknown enum variant but keeps unknown keys in
  every struct's `extra`, so a new key is safe where a new variant is not (IOS_PLAN Part D.1).
  `silence.rs` already places recording-time spans on the edited timeline through the clips;
  the player plays the microphone through the camera's clips and system and device audio through
  the screen's.
- **Decision:**
  - A caption is an ordinary `TextItem` with one extra top-level key,
    `"caption": {"v":1,"track":"mic","locale":"en-US","words":[[start_ns,end_ns,"text"],…]}`,
    word times relative to the item. The output carries
    `"captions": {"v":1,"track","locale","fingerprint"}`. No new `EditOp`, no new enum variant:
    captions are added and removed with `UpsertText` and `DeleteText`, all of one generate in
    one `History` commit, and they restyle, move and ripple like any text.
  - Recognition runs on one track, in recording time, on a 16 kHz mono WAV of that track: `mic`
    if present, else `device_audio`, else `system_audio`; never on the timeline mix. The
    transcript is cached as `thumbs/transcript-v1-<track>-<locale>.json`, so regenerating after
    edits needs no recognizer.
  - `sc_core::captions` (pure Rust, all OSes) does the rest:
    - `to_timeline(words, doc, track)` places words through the clips that track plays through
      (`lane`: the camera's clips for `mic`, the screen's otherwise). Neighbouring clips that
      continue each other's source at the same speed are first merged into one stretch, as the
      fingerprint merges them, so a plain split through a word changes nothing. A word belongs
      to every stretch that holds its midpoint, so a word cut in half goes to the side that
      keeps most of it and a duplicated clip shows its words twice; it is clipped to that
      stretch. Words in hidden or muted clips are not heard and get no caption.
    - `group(words, Limits{max_chars: 32, max_ns: 4 s, gap_ns: 600 ms})` starts a new caption
      after a pause longer than `gap_ns`, when the text would pass `max_chars` characters or the
      caption `max_ns`, and after a word ending in `.`, `?` or `!` (also `…`, `。`, `？`, `！`,
      behind closing quotes) once the caption has three words. Words join with a space except
      between Chinese, Japanese or Thai characters. Every caption lasts at least 300 ms: it
      grows into the pause after it, then into the pause before it, and only when neither has
      room does the next caption start later. Captions never overlap.
    - `fingerprint(doc)` is a SHA-256 over each track's clips (source range, reduced speed,
      muted, hidden), with clip ids ignored and contiguous runs merged, so a split changes
      nothing but any cut, speed, mute, reorder or unlink does. The bytes are fixed-width
      little-endian, so it is the same on every run and platform (a test pins the value).
      The panel offers "Regenerate" when it differs from the stored one, since moving clips
      does not move text.
    - Serde types for both markers (`CaptionMarker`, `OutputCaptions`) and the helper's
      transcript (`Transcript`) keep unknown fields; `is_caption` looks only for the key, so
      "Remove captions" also removes captions a newer version wrote.
  - The recognizer's model is downloaded by the OS only when the user presses "Download from
    Apple"; audio never leaves the device. Tests use `SC_CAPTIONS_FAKE=<transcript.json>`.
- **Alternatives:** a caption track or `EditOp` (older Macs could not open the project);
  recognizing the timeline mix (every edit would need a new run, and two voices would mix);
  keeping a word only when it is wholly inside a clip (cuts would drop words people still hear);
  dropping captions shorter than 300 ms (loses words).
- **Consequences:** Older versions show captions as plain text items and keep the markers.
  Reordering clips leaves captions where they were until the user regenerates. Captions on
  Windows and Linux are out of scope (no recognizer); the core still builds and is tested there.

## ADR-063: SCSpeech recognizer details the plan leaves open

- **Status:** Accepted (2026-12-01, docs/IOS_PLAN.md D7.2 library half; the integrator renumbers
  this entry if another branch takes the number first).
- **Context:** G.7 names SpeechAnalyzer with SpeechTranscriber, word time ranges and
  AssetInventory, and G.6 fixes the transcript JSON. How the library reports model state, what it
  does when the model is missing, and how it cleans up the recognizer's words are left open.
- **Evidence:** `swift test --package-path apple/SimpleCaptureKit --filter SCSpeechTests` with a
  fake recognizer (no microphone, model or network); `SCSpeech` builds for macOS 14 and, with
  xcodebuild, for generic iOS.
- **Decision:**
  - `Transcriber` wraps a `Recognizer` protocol. The real one, `SpeechAnalyzerRecognizer`, is
    `@available(macOS 26.0, iOS 26.0, *)`; `Transcriber.system()` returns nil on older systems,
    which the helper reports as `unsupported`.
  - Model state is `unsupported`, `supported` (downloadable, not installed), `downloading` or
    `installed`, mirroring `AssetInventory.Status`. `transcribe` throws `modelNotInstalled`
    unless the state is `installed`; only `download` (the "Download from Apple" button) reserves
    the locale and runs the installation request.
  - Input must be integer-PCM WAV at 16 kHz, mono, 16-bit (checked from the RIFF header before
    the recognizer runs). Words come from the finalized results' runs that carry
    `audioTimeRange`; they are trimmed, empty ones dropped, times clamped to `[0, file length]`
    with `end >= start`, and sorted by start (ties keep recognizer order). Grouping into
    captions stays in Rust (`captions.rs`, D7.1).
  - Locales are BCP 47 identifiers (`en-US`); `locales()` lists the supported ones sorted, each
    with `installed`.
- **Alternatives:** Downloading the model on first use (G.7 and trap 32 forbid it);
  `SFSpeechRecognizer` on macOS 14 and 15 (needs a speech permission and may use Apple's
  servers; rejected in the plan).
- **Consequences:** `sc-companion transcribe` and `locales` (G.6) are thin wrappers over this
  library and arrive with D4.3/D7.2's helper work. A real run on a `say`-generated WAV is still
  owed by hand, after the D3 spike's P5 shows no permission prompt appears.

## ADR-064: Device link: phone listens, Mac pulls, QR-bootstrapped TLS-PSK

- **Status:** Accepted as the plan's starting point (2026-12-02, docs/IOS_PLAN.md D2.1); the
  wording waits for the owner's ★ Gate D2. Written after the fact: the number was kept free for
  pull request #17 while later entries were merged. The topology and the pairing below have since
  been extended or replaced: ADR-074 (the Mac pushes projects and videos and fetches the phone's
  videos), ADR-076 (every Apple device serves and connects, pairing hands keys both ways, the Mac
  gets `network.server`; its 2026-12-03 update drops QR codes for a typed `SCPAIR2` code),
  ADR-078 (pairing code sent with AirDrop), ADR-081 (the Mac serves from launch unless the person
  turns sharing off), ADR-082 (several connections, reliability), ADR-085 (the phone as a
  remote), ADR-086 and ADR-088 (the phone as a microphone or camera for a Mac recording, with a
  low-rate preview picture) and ADR-091 (progress on both sides). What stays from this entry: one
  `_simplecapture._tcp` Bonjour service on the local network, TLS-PSK with a per-device link key,
  length-prefixed JSON and data frames, resumable copies checked by SHA-256, and landing through
  `.sc-incoming` without overwriting.
- **Context:** The Mac app should pull projects from the phone on demand (decision 8 of the plan)
  without a cloud service, an account or a new Mac entitlement. iOS suspends background apps, and
  the Mac already holds the outgoing-network entitlement.
- **Decision (as planned):** The phone runs an `NWListener` and advertises `_simplecapture._tcp`
  only while the app is in the foreground and "Copy to Mac" is on; the Mac runs an `NWBrowser`
  and one `NWConnection` only while its copy sheet is open or a pull runs (`includePeerToPeer` on
  both). TLS 1.2 with `TLS_PSK_WITH_AES_128_GCM_SHA256`: identity `sc-link-1` with the phone's
  random 32-byte link key, or `sc-pair-1` with a one-use 120-second secret that the Mac shows as
  a QR code (`SCPAIR1.<secret>.<mac id>.<mac name>`). Length-prefixed JSON and data frames, one
  request in flight, resumable `get` with a SHA-256 per file and a `rev` per project
  (IOS_PLAN.md G.5; wire details in ADR-061). Projects land through `.sc-incoming/<id>.part/` and
  are never overwritten.
- **Alternatives:** The Mac listening (a new entitlement and an inbound surface; adopted later by
  ADR-076 so phones and other Macs can reach a Mac); MultipeerConnectivity (no resume); HTTP (a
  server on the phone and an HTTP client on the Mac, which the policy forbids); a typed pairing
  code (brute-forceable offline; adopted later by ADR-076 with a 50-bit code, a limit of three
  failed handshakes and a sealed X25519 key exchange inside the session).
- **Consequences:** No forward secrecy for the link-key sessions: a captured session can be
  decrypted by someone who later learns that link key (ADR-076's pairing session adds an X25519
  exchange, the copies after it do not). Forgetting a device deletes its key here; a device that
  keeps a key after being forgotten can still connect while the other one serves, until it is
  given a new key (ADR-076's threat model). Over a USB cable the link is expected to work through
  the same Bonjour route, but this is not promised.

## ADR-065: Swift lives in a bundled helper, sc-companion

- **Status:** Accepted (2026-12-02, docs/IOS_PLAN.md D2.1; the D3 spike confirmed it, ADR-071).
  Written after the fact (see ADR-064's status). Since ADR-081 the app starts the helper at launch
  while "Keep sharing while simple-capture is open" is on (the default), not only when the copy
  sheet opens or captions are generated.
- **Context:** The device link (Network.framework) and on-device captions (SpeechAnalyzer) are
  Swift-only APIs. The Rust app must keep zero networking symbols, and a Swift crash must not take
  down a recording.
- **Decision:** `apple/SimpleCaptureKit` builds a bare executable `sc-companion` that the Tauri app
  bundles next to the FFmpeg helpers. It speaks one JSON object per line over stdin/stdout
  (IOS_PLAN.md G.6, extended by ADR-072 to ADR-091) and exits within a second of stdin closing.
  Link keys and `peers.json` never pass through Rust. Its entitlements are exactly `app-sandbox`
  and `inherit`.
- **Alternatives:** Linking Swift into the Tauri binary (`swift-rs`); Network.framework through
  objc2 from Rust.
- **Consequences:** The planned fallback (the same package as a static library with three
  `@_cdecl` functions) was not needed (ADR-071). Every networking symbol of the Mac app is in this
  helper; `scripts/ci/netcheck.sh` keeps it that way.

## ADR-066: "Never connects to the internet" replaces "no networking code"

- **Status:** Proposed (2026-12-02, docs/IOS_PLAN.md D2.1); waits for the owner's ★ Gate D2.
  Written after the fact (see ADR-064's status) and brought up to date on 2026-12-04 with what
  the apps do now. Replaces SPEC.md's "100% local" non-negotiable and its "No networking code
  anywhere" definition-of-done line.
- **Context:** The privacy promise was "no networking code". The device link needs networking
  code on the local network, while the promise users care about is that their recordings never go
  to a server. Since D2.1 was written the link has grown: every Apple device pairs with every other
  and copies projects and exported videos both ways (ADR-074, ADR-076), the Mac shares from launch
  unless turned off (ADR-081), the phone can be a remote for the Mac's recorder (ADR-085) and a
  microphone or camera for a Mac recording with a low-rate preview picture (ADR-086, ADR-088).
  Handoff (ADR-081) and AirDrop and the share sheet (ADR-077) use Apple's own system services, and
  macOS may download a speech model from Apple when the person asks for it (ADR-063).
- **Decision:** The promise is "the app never connects to the internet". The only networking
  code is the device link in `apple/SimpleCaptureKit/Sources/SCLink` (the Mac app reaches it
  through `sc-companion`): local network only, encrypted, and only with devices the person paired.
  Windows and Linux builds contain none. Things the system does on the person's request are
  described as Apple's, not the app's: AirDrop and the share sheet, Handoff, and the speech-model
  download. iCloud Drive (D9) is not built, so no text mentions it until it is; when it is, it is
  off by default and described where it exists. `scripts/ci/netcheck.sh` enforces where
  networking APIs may appear and forbids URL loading everywhere. User-facing texts change with
  D6.4, not here.
- **Alternatives:** Keeping "no network connections" and treating the link as an exception (it is
  not true once a Mac serves at launch); listing every Bonjour and TLS detail in the promise (the
  ADRs and PRIVACY.md carry them).
- **Consequences:** The SPEC's non-negotiable and definition-of-done lines change (this pull
  request). README, PRIVACY.md, the About text and the App Review notes say the same sentence
  (D6.4).

## ADR-067: Phone projects use existing source kinds; unreadable projects stay visible

- **Status:** Accepted (2026-12-02, docs/IOS_PLAN.md D2.1). Written after the fact (see ADR-064's
  status); the second half was built in D5.1 and is recorded in detail in ADR-068.
- **Context:** `ProjectV1::load` fails on an unknown enum variant, so a phone project with a new
  source kind would vanish from older Mac versions' Library.
- **Decision:** Phone projects are ordinary version-1 projects with existing `SourceDescriptor`
  variants (`Camera`, `Display`), existing container and codec strings, and provenance in `extra`
  (`recording.ios`, top-level `imported_from`). The Mac Library keeps a `.sc` folder that fails to
  load visible, greyed out, with Show and Move to Trash (D5.1), instead of dropping it.
- **Consequences:** A phone project made today loads in desktop 0.1.0 unchanged; the iOS repo's
  `assemble.rs` and its tests guard the shapes, and `crates/core/tests/phone_fixture.rs` (D5.3)
  loads a phone-made fixture.

## ADR-068: Unreadable projects stay in the Library

- **Status:** Accepted (2026-12-02, docs/IOS_PLAN.md task D5.1).
- **Context:** The Library dropped any `.sc` folder whose `project.json` failed to load, so a
  damaged project, or one written by a newer version (a phone project from a later release), was
  invisible and could only be found in the file manager. The plan says such a folder is listed
  greyed out with only Show and Move to Trash, and that the editor refuses a project whose track
  files are missing. It does not say what the entry's other fields hold.
- **Evidence:** `cargo test -p simple-capture-app library::tests` (a newer `schema_version`, a
  broken `project.json` and a decoy inside `.sc-incoming`) and `editor::tests`;
  `cargo test -p simple-capture-core missing_files`; `pnpm --dir ui test`.
- **Decision:**
  - `ProjectSummary.unreadable` holds a sentence for the person: "made by a newer version of
    simple-capture" when `schema_version` is above the one this build reads, "has no
    project.json" for a journal-only folder, otherwise "can't be read:" and the load error.
  - The entry's title is the folder name without `.sc`, `created_at` is the folder's modified
    time in UTC, `state` is `damaged` (the field is not optional, and the UI checks `unreadable`
    first), `duration_ns` is null and `bytes` is the folder size.
  - `latest_editable` skips unreadable entries. `library_trash` (through `library_dir`) no longer
    requires the project to load; the "still recording" guard applies only to a project that
    loads. Rename and Export still load the project and fail as before; the UI hides them.
  - `ProjectV1::missing_files` checks `exists()` on each track's path inside the folder; a track
    whose `file` is not project-relative cannot be loaded at all, so it never reaches the check.
    `editor_open` returns "This recording is missing files: a, b" before touching the session.
  - The listing skips the `.sc-incoming` staging folder by name (its name does not end in `.sc`
    either, so this is belt and braces for D5.2 and D6).
- **Alternatives:** a new `unreadable` value of `ProjectState` (that enum is part of the project
  format, where a new variant would make older builds fail to load; Part I trap 8); parsing the date from the folder name (most folders have one, but a renamed
  folder does not, and the modified time always exists).
- **Consequences:** A journal-only folder left by a crash before the first `project.json` now
  shows in the Library as unreadable until the launch recovery scan rebuilds it.

## ADR-069: Landing copied-in projects, and "Add from folder…"

- **Status:** Accepted (2026-12-02, docs/IOS_PLAN.md task D5.2).
- **Context:** G.5 "Landing on the Mac" says how a project pulled from a phone lands in the
  Library, and D5.2 reuses it for a `.sc` folder the person picks. The plan leaves open what
  `imported_from` holds for a folder (there is no phone and no `rev`), what counts as the `rev`
  of a Library project that was never imported, and where the time in the folder name comes from.
- **Evidence:** `cargo test -p simple-capture-app import::` (8 tests: rename on the same volume
  keeps the inode on unix, missing track, duplicate id at the same and at a new `rev`, a native
  project with the same id, the G.5 `rev` lines, the copy skipping `.lock` and `thumbs/`, the
  sweep); `pnpm --dir ui test` (the footer button and the mock action).
- **Decision:**
  - `app/src/import.rs` holds `land(part, root, &Origin{device_id, rev})`, `sweep(root)`,
    `rev(dir)` (the G.5 definition over the G.5 file list) and `import_folder(src, root)`.
  - A folder import computes `rev` over the copied files and writes
    `imported_from{device_id: null, project_id, rev}`. A device-link pull (D6) passes the phone's
    `device_id` and the manifest's `rev`.
  - A Library project matches when its `id`, or its `imported_from.project_id`, equals the
    incoming `id`. Its `rev` is `imported_from.rev` when it has one; a project recorded on this
    Mac has no known `rev`, so a match on it always lands a copy with a fresh id (never "Already
    on this Mac"). `land` answers "Already on this Mac" as its error text, and the caller deletes
    the `.part` folder. `imported_from.project_id` stays the original id on a copy, so importing
    the same files again finds it.
  - The folder name is `create_project_dir`'s for the recording's own `created_at` wall-clock
    time and title (so a phone project keeps the name it had on the phone, plus " 2" on a clash);
    `land` reserves the name with `create_project_dir`, removes the empty folder and renames
    `.part` onto it, which works on all three OSes (Windows will not rename onto an existing
    folder). `.part/.manifest.json` is deleted before the rename.
  - "Add from folder…" refuses a folder that is not a project folder or that is already inside
    the Library, checks `bytes × 1.1` against free space like G.5 step 1, deletes a leftover
    `.part` for the same id, copies with `std::fs::copy`, and deletes the `.part` folder on any
    failure. `null` means the person cancelled.
  - `sweep` runs at launch (with the existing `.part` file sweep) and before each folder import.
    Staleness is the newest modification time of the `.part` folder and everything in it.
  - Paths in `rev` are the names as the file system returns them; no NFC normalisation (there is
    no Unicode crate in the app, and the phone side hashes the same way it lists).
- **Alternatives:** hashing every Library project to learn its `rev` (slow on large Libraries,
  and any edit changes `project.json` anyway); refusing a same-id folder outright (the plan says a
  different `rev` makes a new folder); keeping the source folder's own name (it may not follow
  the pattern, and the phone's folder name is never sent).
- **Consequences:** Adding a copy of a project that is already in the Library makes a second
  project with a fresh id; adding the same folder twice says "Already on this Mac".

## ADR-070: The FFmpeg helper reads AVFoundation tracks through the fps filter

- **Status:** Accepted (2026-12-02, docs/IOS_PLAN.md task D5.3, its "if Windows or Linux decode
  the wrong frame" step).
- **Context:** On Windows and Linux the editor decodes tracks with the FFmpeg helper
  (`crates/tracks/src/reader.rs`), which pipes frames with `-fps_mode passthrough` and labels
  frame `k` as `k / fps`. That holds for the helper's own `.mkv` tracks (constant-rate slots from
  0) but not for `.mov` tracks written by AVFoundation on an iPhone or a Mac: their frame rate
  varies and their first frame need not be at 0 (G.1 sets `first_sample_offset_ns` assuming the
  video reader adds the in-file time of the first frame, as AVFoundation does).
- **Evidence:** `crates/tracks/tests/phone_fixture.rs` on the phone fixture's camera track, which
  starts at 0.1 s: with passthrough the frame at 1.0 s came back as index 30 instead of 27.
  With the change the test passes with the bundled LGPL helper and with FFmpeg 9.1 from
  Homebrew, checking every frame's time, the frames at 0.5, 1.0 and 1.5 s and the last frame of
  both video tracks; the helper `roundtrip` tests still pass. `crates/av-apple/tests/
  phone_fixture.rs` checks the same frames through AVFoundation.
- **Decision:**
  - For a track whose file ends in `.mov`, the helper reader adds `-vf fps=<fps>:start_time=<t>`
    (the track's own frame rate from `ffmpeg -i`) and labels frame `k` as
    `start + k / fps`, where `start` is the container's `start:` time. FFmpeg already moves that
    start (or the `-ss` point) to 0, so `t` is 0 without a seek and half a frame after one, which
    is where frame `k` sits after the existing `-ss (k − 0.5) / fps`. A seek target counts from
    `start`.
  - `.mkv` tracks (the helper's own) keep passthrough and are unchanged.
  - *Changed 2026-12-27:* every file takes the filter, since videos laid over the video (ADR-129) come from
    everywhere, `.mkv` from Linux screen recorders included. The helper's own tracks come out as they are; only
    `.mov` counts from its `start:` time. A picture that the file says to turn a quarter is
    turned by FFmpeg, so its width and height are swapped; Media Foundation doesn't turn, so on Windows such a file
    is read by the helper. Before this a phone's upright video was garbled on Linux and on its side on Windows
    (`a_video_from_a_phone_is_upright_and_in_time`, `a_video_from_a_phone_is_turned_upright`).
  - Audio is unchanged: the audio reader ignores the in-file start by design (G.1).
- **Alternatives:** passthrough with only the start time added (still wrong for variable frame
  rate footage, which every real phone recording is); `-copyts` with `start_time=0` (pads the
  lead-in with copies of the first frame and breaks the `-ss` arithmetic).
- **Consequences:** Windows and Linux read Mac and phone `.mov` tracks on the same timeline as
  AVFoundation. One difference stays: AVFoundation returns a blank frame for the time before a
  track's first sample, the helper returns nothing there. The fps filter duplicates or drops
  frames to hold a variable-rate track on the nominal rate, which is what the player expects.

## ADR-071: Helper spike results: sc-companion stays a bundled helper

- **Status:** Accepted for the agent-run criteria (2026-12-02, docs/IOS_PLAN.md D3.1); provisional
  until the owner runs P3 and the recognition half of P5 (★ Gate D3, open). Records the spike
  result for ADR-065 ("Swift lives in a bundled helper, sc-companion", pull request #17).
- **Context:** D3.1 asks for a throwaway `sc-companion probe-link [--endpoint H:P]` and
  `probe-speech --wav F`, run against `sc-link-fixture`, before D4.3 and D6 build on the helper.
  The spike is branch `spike/companion` (370bf46 and later, never merged); it also carries the
  D6.1 bundle and check edits and, for P3 only, an `SC_SPIKE_PROBE_LINK` switch that makes the
  app start `sc-companion probe-link` and log what it prints.
- **Evidence:** run on macOS 26.7.3 with Xcode's Swift 6.4.2.

  | # | Result | What ran and what it printed |
  |---|---|---|
  | P1 | pass | `swift build -c release --arch arm64 --product sc-companion --package-path apple/SimpleCaptureKit`: `Build complete! (7.06 sec)`. Swift 6.4's default build system puts it in `.build/out/Products/Release` with a `.build/release` symlink, not `.build/arm64-apple-macosx/release` (D4.3's `locate` checks both). |
  | P2 | pass | `sc-link-fixture --serve DIR --port 0 --key K` then `sc-companion probe-link --endpoint 127.0.0.1:64892 --key K` (TLS 1.2 PSK, `hello`, `ping`, `list`): `ok`, exit 0. With another key: `fail transport(…connectFailed("-9820: bad MAC"))`, exit 1. |
  | P3 | owner | Not run by an agent (it shows the Local Network prompt). Steps in docs/STATUS.md under the gate table. |
  | P4 | pass | `SC_MAS_HELPERS=<the LGPL helpers> scripts/mas-build.sh --adhoc` with the D6.1 edits on the spike branch: `mas-check: …/simple-capture.app and …/simple-capture_0.1.0_mas.pkg pass (ad hoc)`, then the `.pkg` path; 5 min 19 s. `Contents/MacOS/sc-companion` (1.6 MB) is signed `com.simplecapture.desktop.sc-companion` with the hardened runtime and exactly `app-sandbox` + `inherit`; `nm -u` shows no `NSURLSession` or `CFNetwork`; Info.plist has `NSLocalNetworkUsageDescription` and `NSBonjourServices = [_simplecapture._tcp]`; `scripts/mas-check.sh --entitlements` passes unchanged. The helper links Foundation, Network, Security, CryptoKit, CoreMedia, AVFAudio and (weakly) Speech. |
  | P5 | partial | `say -o x.aiff "Hello from simple capture. This is a test of on device captions."`, `afconvert -f WAVE -d LEI16@16000 -c 1 x.aiff x.wav` (3.98 s), `sc-companion probe-speech --wav x.wav`: `model en-US supported`, `model not installed; not downloading it`, exit 4. No permission prompt appeared, the process was not stopped by privacy checks, and the unified log shows no TCC entry for it. `SpeechTranscriber.installedLocales` lists en-US, but `AssetInventory.status` answers `supported` and no locale is reserved, so word timings need the owner to approve the download (gate steps). |
  | P6 | pass | `probe-link --hold` exits 0.005 s, 0.005 s and 0.002 s after its stdin closes (three runs). |

- **Decision:** Go, provisionally: P1, P2, P4 and P6 pass, so the helper architecture of ADR-065
  stands and D4.3 builds on it. If the owner's P3 run shows the prompt naming the wrong program or
  never appearing, the D3 fallback (the package as a static library with three `@_cdecl`
  functions) needs the owner's yes. If P5 shows a speech permission prompt, captions on the Mac
  need `NSSpeechRecognitionUsageDescription` and agents keep to canned transcripts (owner
  decision in D3).
- **Alternatives:** Downloading the speech model to finish P5 here (the task forbids it without
  the owner); running P3 under the dev host (it has no Local Network strings, and trap 21 forbids
  editing it).
- **Consequences:** D6.1 redoes the spike's bundle edits on its own branch: `stage-helpers.sh`
  copies the helper from `swift build … --show-bin-path`; `mas-check.sh` applies the LGPL check
  to the FFmpeg helpers only, requires `sc-companion` with no `NSURLSession`/`CFNetwork` imports,
  four signed executables and both Info.plist keys. The spike's `SC_SPIKE_PROBE_LINK` switch is
  never merged (the shipped app starts the helper only on `link_open`).

## ADR-072: sc-companion link: details the plan leaves open

- **Status:** Accepted (2026-12-02, docs/IOS_PLAN.md D4.3; the integrator renumbers this entry if
  another branch takes the number first).
- **Context:** G.6 fixes the command and event names of `sc-companion link`, the test hooks and
  the one-second exit. It leaves open the key that names a command, where the helper keeps its
  state, how devices are listed, how connections are used, what a failed `list` or `pull` says,
  how the QR matrix is shaped and how pairing picks a phone. D4.3 also needs the helper's logic
  testable without a network.
- **Evidence:** `swift test --package-path apple/SimpleCaptureKit` (79 tests; 16 new in
  `SCCompanionTests`: a fake transport for every command, the QR rows read back with CoreImage's
  QR detector, and one loopback run of the real transport against an in-process `LinkServer`);
  `cargo test --locked -p simple-capture-helpers` including `tests/companion_link.rs`, which
  drives the built helper against `sc-link-fixture` through `SC_LINK_ENDPOINT`/`SC_LINK_KEY`,
  pulls a project byte for byte and sees the helper exit within one second of stdin closing.
- **Decision:**
  - Commands are `{"cmd": NAME, ...}`; events are `{"ev": NAME, ...}`. Lines that are not JSON or
    not a known command are skipped with a note on stderr. Nothing the helper writes to stdout or
    stderr carries a link key, the QR secret or `peers.json`; the QR module matrix in `pair_qr`
    is the one place the secret leaves the process, as G.5 step 1 intends.
  - The logic lives in a library target `SCCompanion` (not a product) with a `LinkTransport`
    protocol; the executable wires it to `LinkBrowser` and `LinkClient`. `SCCompanion` does not
    import Network itself, so netcheck's rule (Network only under `Sources/SCLink`) still holds.
  - `--state-dir` holds `peers.json` (through `PeerStore`, mode 0600) and `mac_id`, eight random
    hex digits made on the first pairing and reused. The app passes `<app data dir>/link`.
  - `devices` lists every paired phone by its full `device_id`, `online` when a Bonjour service
    without `pair=1` advertises its TXT `id`. With `SC_LINK_ENDPOINT` the helper never browses:
    `browse_start` reports `ready`, says `hello` once with `SC_LINK_KEY` and lists that phone as
    online.
  - Each `list` and `pull` opens its own TLS connection and closes it with `bye{done}`. A `list`
    also fetches changed posters (`@poster`, checked against `poster.sha256`) to
    `<cache-dir>/posters/<device>/<project id>.jpg` (ids that are not `[A-Za-z0-9_-]` get no
    poster) and reports that folder as `poster_dir`. A failed `list` still sends `projects`, with
    `projects: []` and `error{code,message}`.
  - `pull.dest` is the `.part` folder the app chose. After every file is verified the helper
    sends `done{project,rev}` and then `pull_done`. One pull runs at a time; another `pull`
    answers `pull_failed{code:"busy"}`. `cancel` closes the connection (`bye{user}`) and answers
    `pull_failed{code:"canceled"}`.
  - `pull_failed{project,code,message,resumable}` codes are the G.5 error codes plus
    `background` (the phone left the foreground), `offline` (no connection; a wrong key ends
    here too), `no_space` and `unknown_device`. `resumable` means the `.part` folder was kept and
    a retry continues from it.
  - `progress` events are at least 250 ms apart; `bps` is bytes moved in this run over its
    elapsed time.
  - `pair_begin` makes a new 32-byte secret (CryptoKit) every time and answers
    `pair_qr{rows, expires_s}`: `CIQRCodeGenerator` at correction level M, one string of `0`/`1`
    per row, quiet zone removed (the UI draws its own). The helper tries services with `pair=1`
    (at most 8, 5 s handshake each), never retries one that refused until it disappears, and
    looks again every second. `pair_failed{code}` is `expired`, `canceled` (after
    `pair_cancel`) or `internal`. With `SC_LINK_ENDPOINT` it tries that address every second.
  - When stdin closes the helper closes any connection and exits, with a 0.5 s cap.
  - Rust: `HelperKind::Companion` (`companion`, `SC_COMPANION`, bundled as `sc-companion`); debug
    builds look in `apple/SimpleCaptureKit/.build/arm64-apple-macosx/release` (the plan's path)
    and then `.build/release`, because Swift 6.4's default build system writes to
    `.build/out/Products/Release` and keeps only the `.build/release` symlink.
    `JsonLines::spawn_command` takes a prepared `Command` (the tests set the hooks this way) and
    `close(grace)` closes stdin and waits; `simple-capture-helpers` now depends on the workspace's
    `serde_json` (one new edge in `Cargo.lock`, no new crate).
- **Alternatives:** One long-lived connection per device (the phone serves one connection at a
  time, so an open list connection would block a pull); a `list_failed` event (one more name for
  the UI to handle); testing the executable target directly (top-level code in `main.swift`).
- **Consequences:** The phone shows "On your Mac" once the files are verified, before the app
  lands them; a landing that then fails (for example a full disk) leaves that mark set. D6.2 maps
  `background` to the "Paused" state and the other resumable codes to a "Try again" button.

## ADR-073: sc-companion transcribe and locales: details the plan leaves open

- **Status:** Accepted (2026-12-02, docs/IOS_PLAN.md D7.2 helper half; the integrator renumbers
  this entry if another branch takes the number first). Amends ADR-063 on what `installed`
  means.
- **Context:** G.6 names `sc-companion transcribe --wav F --locale L --out J` (writing
  `{"v":1,"locale":L,"words":[{"start_ns","end_ns","text"}]}`) and `sc-companion locales`, and
  D7.2 says the helper answers `unsupported` before macOS 26. What the helper prints, how it
  exits and what `locales` reports are open. On this Mac (macOS 26.7.3) a read-only probe found
  `SpeechTranscriber.installedLocales` listing en-US and eight other English locales while
  `AssetInventory.status(forModules:)` answers `supported` for every `SpeechTranscriber`
  configuration and `AssetInventory.reservedLocales` is empty: the model files are on the Mac,
  but this process has not reserved them, so `transcribe` (which requires `installed`, ADR-063)
  refuses.
- **Evidence:** `swift test --package-path apple/SimpleCaptureKit` (85 tests; `SpeechCommandsTests`
  drive both commands with a fake recognizer, and `testInstalledFollowsModelStatusNotInstalledLocales`
  covers the case above); the release helper run by hand on a `say`-generated 16 kHz WAV prints
  `{"code":"model_not_installed","message":"the speech model for en-US is not on this Mac","ok":false}`
  and writes nothing; `sc-companion locales` lists 30 locales, none installed.
- **Decision:**
  - Each command prints one JSON line on stdout: `{"ok":true,...}` and exit 0, or
    `{"ok":false,"code","message"}` and exit 1 (2 for bad arguments, code `bad_request`).
    `transcribe` answers `{"ok":true,"locale","words":N}` after writing `--out` atomically; it
    writes nothing on failure. `locales` answers `{"ok":true,"locales":[{"id","installed"}]}`.
  - Codes: `unsupported` ("Captions need macOS 26 or later", when `Transcriber.system()` is nil),
    `unsupported_locale`, `model_not_installed`, `bad_wav`, `recognition`, `io`, `bad_request`,
    `internal`.
  - `locale` in the transcript is the BCP 47 form of `--locale` (`en_US` becomes `en-US`).
  - `LocaleInfo.installed` is now `modelStatus == installed`, the same test `transcribe` applies,
    instead of membership in `installedLocales`, so the Captions panel never offers Generate for
    a language `transcribe` will refuse.
  - The commands live in `SCCompanion.SpeechCommands` (which now depends on `SCSpeech`) so they
    are tested without the executable; the helper never downloads a model.
- **Alternatives:** Treating `installedLocales` as installed and letting recognition try (it may
  fail later, or fetch assets on its own, which trap 32 forbids); exit codes without a JSON line
  (the app would have to parse stderr).
- **Consequences:** On this Mac captions need the explicit "Download from Apple" step once
  (AssetInventory reservation and installation request), which is expected to finish without a
  large download because the files are already present; until then the by-hand recognition run
  that D7.2 asks for cannot happen. D7.3 needs a helper command for that button (G.6 names none
  yet); `Transcriber.download` already implements it.

## ADR-074: Device link: exports and push, both directions

- **Status:** Accepted (2026-12-03, at the owner's request that "Copy to Mac" work both ways, for
  whole projects and for exported videos; the integrator renumbers this entry if another branch
  takes the number first). Extends docs/IOS_PLAN.md G.5 (device link protocol) and G.6
  (`sc-companion` stdio contract), which are frozen; nothing in them is replaced.
- **Context:** G.5 lets the Mac only pull projects from the phone. The owner wants the Mac to send
  a project or an exported video to the phone (for example to post from the phone) and to fetch
  the phone's exported videos as well as its projects. G.5's topology stays: the phone is the
  TLS-PSK server (`NWListener`, `LinkServer`), the Mac always connects (`LinkClient`, driven by
  `sc-companion link`), one connection and one request in flight at a time. Pushes are therefore
  requests the Mac sends. Protocol version stays 1; the new requests are optional features named
  in `hello_ok.features` (G.5 already carries that list, empty until now), so a phone without them
  keeps answering `error unknown_type` as G.5 says for any unknown `t`.
- **Evidence:** `swift test --package-path apple/SimpleCaptureKit` 105 tests pass (20 new):
  golden bytes and round trips for all 13 new messages; loopback (127.0.0.1, never Bonjour) list
  and pull of an export, `get_export` from an offset hashing the whole file, pushing an export
  (bytes arrive, SHA-256 checked, `already` on a repeat, `Clip 2.mp4` for a different file under
  the same name), pushing a project (`.lock`, `thumbs/**` and dot files stay on the Mac; the
  phone lists the project afterwards; a changed copy lands as `Take 2.sc`), a hand-driven phone
  that sees `project.json` sent last and every data frame within `max_chunk`, a push resumed after
  the connection dropped mid-file (`have` reports the verified file whole and the partial one at
  its length; the second push continues from there), a corrupted `put` answered `error io` and
  deleted, `put_cancel`, `too_large`, sixteen bad `put_begin`s answered `bad_request`, and every
  new request answered `unknown_type` by a server without the features. `SCCompanionTests` drive
  `exports`, `pull_export` and `push` through the fake transport (including `busy` across all
  transfers) and once through the real transport over loopback. `cargo test --locked -p
  simple-capture-helpers --test companion_link` drives the built `sc-companion` against
  `sc-link-fixture --exports` through `SC_LINK_ENDPOINT`/`SC_LINK_KEY`: lists and pulls an export,
  pushes an export and a project byte for byte.
- **Decision:**
  - Features: `exports` (the phone serves its exported videos) and `push` (the phone accepts
    projects and exports from the Mac). A request of a feature the phone did not advertise gets
    `error unknown_type`, and the connection stays open.
  - Messages (JSON frames as in G.5; requests carry `id`, replies `re`):

    | Request | Reply |
    |---|---|
    | `exports{}` | `exports_ok{exports:[{id,name,bytes,created_at,kind}]}`; `id` = `name` = the file name, one NFC path segment not starting with a dot; `kind` is `video` (mp4, mov, m4v) or `gif` (gif); `created_at` RFC 3339 |
    | `get_export{export,offset}` | `get_ok{bytes,offset}`, then data frames totalling `bytes − offset`, then `get_end{sha256}` (of the whole file), exactly like `get` |
    | `put_begin{kind,name,total_bytes,files:[{path,bytes,sha256}]}` | `put_begin_ok{token,have:[{path,bytes}]}` |
    | `put{token,path,offset}` | `put_ok{}`; then the Mac sends data frames (each at most `max_chunk`) totalling the file's `bytes − offset` |
    | `put_end{token,path}` | `put_end_ok{}` when the complete staged file matches the `sha256` from `put_begin`; otherwise the phone deletes it and answers `error io` |
    | `put_commit{token}` | `put_commit_ok{name,already}`: `name` is what the item is called on the phone, `already` is true when the phone already had identical content |
    | `put_cancel{token}` | `put_cancel_ok{}`; the staging for `token` is deleted (an unknown token is not an error) |

  - `put_begin.kind` is `project` or `export`. An export is exactly one file whose path equals
    `name`, and its extension is mp4, mov, m4v or gif. A project's `name` is its folder name
    ending in `.sc`; its paths follow the G.5 rules (relative, `/`-separated, NFC, no `..`, no
    empty segment, no segment starting with a dot), never `thumbs/**` or `.lock`, no duplicates,
    and `project.json` is required. `total_bytes` must equal the sum of the files' `bytes`. Any of
    these failing is `bad_request`; so is a `token` that is not 32 lowercase hex digits.
    `total_bytes × 1.1` not fitting in the receiver's free space is `too_large`.
  - `token` is the first 32 hex digits of SHA-256 over `sc-put-1\0<kind>\0<name>\0<rev>`, with
    `rev` computed from `files` as in G.5, so the same push gives the same token whatever the
    file order and a retry after a dropped connection resumes. `have` lists every file: a
    verified file reports its full size, a partial file its staged length (0 when absent). A file
    found complete but unverified (the connection dropped before `put_end`) is hashed during
    `put_begin`, so `have == bytes` always means verified. An empty file is verified at once.
  - `put.offset` may not exceed what is staged (staged bytes after it are cut) or the file's
    size. While a `put`'s data is arriving, any JSON frame, a frame that overruns the file, or a
    write failure ends the connection with `error{code}` without `re`; bytes already written stay
    for a resume. Unknown token or path: `not_found`. `put_commit` with any file not verified:
    `not_ready`; landing failures are `bad_request` or `io`.
  - Timeouts on the Mac: `exports`, `get_export`, `put` and `put_cancel` 30 s like `get`;
    `put_begin`, `put_end` and `put_commit` 300 s like `manifest`, because the phone may hash a
    large file before answering. The phone reads a `put`'s data with the 30 s request timeout.
  - The Mac sends what a pull would: everything in the project folder except `.lock`,
    `thumbs/**` and dot segments, paths converted to NFC, tracks first and `project.json` last,
    skipping files `have` reports whole and resuming partial ones at the reported length. A file
    the phone answers `error io` for is sent once more from offset 0. An exported video pulled
    to the Mac goes to a hidden partial file in the destination folder, is checked against
    `get_end.sha256` and renamed to its name, or `<stem> 2.<ext>` and so on when taken; it never
    overwrites and is deleted on any failure (no resume, since exports are single files).
  - Library API (SCLink): `ExportProvider` and `DirectoryExportProvider(folder:)`;
    `LinkReceiver` (`land(kind:name:staged:)`, `freeBytes()`), `LandResult{name, already}`,
    `ReceiverError` and the reference `DirectoryLinkReceiver(projects:exports:)` (never
    overwrites: identical content is `already`, otherwise the name gets " 2", " 3" …; it leaves
    `project.json` as sent, while the phone app's receiver gives a copy a fresh id through its
    engine); `StagingInbox(root:)`, which keeps `<root>/<token>/state.json` and `data/` on disk so
    a push resumes on a new connection or after a restart; `LinkServer(provider:exports:receiver:
    stagingRoot:device:configuration:)`, advertising the features it was given (staging defaults
    to a folder in the temporary directory; the app should put it on the receiver's volume);
    `LinkClient.exports()`, `pullExport(id:to:progress:)`, `push(kind:source:progress:)` and
    `putCancel(token:)`; server event `received(kind:name:already)`.
  - `sc-companion link` (G.6 additions). Commands: `exports{device}`,
    `pull_export{device,export,dest}` (`dest` is an absolute folder), `push{device,path,kind}`
    (`path` absolute, `kind` `project` or `export`). Events: `exports{device,exports}` (on
    failure `exports: []` with `error{code,message}`, like `projects`); `progress` with `export`
    or `push` (the pushed path) in place of `project`, at most 4 per second; `pull_done{export,
    dest,path}` (`path` is the file written); `pull_failed{export,code,message,resumable}`;
    `push_done{device,path,name,already}`; `push_failed{device,path,code,message,resumable}`.
    Codes are those of `pull_failed`. Pulls, export pulls and pushes share one transfer slot:
    another one meanwhile answers `busy`, and `cancel` stops whichever is running (a cancelled
    push keeps the phone's staging, so the next push of the same item resumes).
  - `sc-link-fixture --exports DIR` serves the videos in DIR and accepts pushes: projects land in
    the `--serve` folder, exports in DIR, staged in `<serve>/.sc-link-staging`.
- **Alternatives:** The phone connecting to the Mac to push (a second listener and a second
  discovery path, and the Mac would need a Local Network server); a protocol version 2 (every
  version-1 peer would have to be upgraded together, while optional features keep old phones
  working); pushing through `get`-style requests that the phone answers with data (it would
  invert request and reply roles); resuming export pulls (exports are single files the phone
  can resend quickly; the push direction resumes because the phone may leave the foreground
  during a long upload).
- **Consequences:** The iOS repo mirrors these messages after `just engine-bump` and supplies
  its own `ExportProvider` (its exports folder) and `LinkReceiver` (lands projects through its
  engine with a fresh id, exports into its exports folder), and turns staging into a folder next
  to its Library. The Mac app (D6.2/D6.3) needs UI for "Send to iPhone" and for the phone's
  exports; until then the helper commands are tested but unused. Staging folders of pushes that
  are never committed or cancelled stay on the phone until it removes them.

## ADR-075: The device link in the Mac app: details the plan leaves open

- **Status:** Accepted (2026-12-03, docs/IOS_PLAN.md D6.1 to D6.3 and D6.5 with the ADR-074
  additions; the integrator renumbers this entry if another branch takes the number first).
  Provisional until ★ Gate D6. Replaces nothing in the plan except the footer button's label
  (D6.3 "Copy from iPhone or iPad…"), below.
- **Context:** D6.2 names the `link_*` actions and three events, and D6.3 the sheet's states. The
  owner asked (2026-12-03) for copying both ways, for projects and for exported videos; ADR-074
  added `exports`, `pull_export` and `push` to the helper. The plan does not say what the events
  carry, where a phone video goes on the Mac, how a video is chosen for sending, how a paused copy
  resumes, when the helper stops, or where the land-into-a-Library test lives.
- **Evidence:** `cargo test --locked -p simple-capture-app link:: import::` (the loopback test
  drives the built `sc-companion` against `sc-link-fixture --exports` through `SC_LINK_ENDPOINT`
  and `SC_LINK_KEY`: list with a poster, pull and land into a temporary Library with
  `imported_from`, "Already on this Mac" on the second pull, an exported video fetched to the
  cache and saved twice as `Demo.mp4` and `Demo 2.mp4`, a video and the landed project pushed
  byte for byte, `already` on a repeated push, no link key in any event, the helper stopped on
  `link_close`); `pnpm --dir ui test` (the mock covers pairing, pull, export pull and push both
  ways); `scripts/mas-build.sh --adhoc` with `sc-companion` bundled.
- **Decision:**
  - **Actions** (`app` command, `action` = name): `link_open`, `link_close`, `link_pair_begin`,
    `link_pair_cancel`, `link_projects{device}`, `link_pull{device,project}`, `link_cancel`,
    `link_forget{device}` from the plan, plus `link_exports{device}`,
    `link_pull_export{device,export}`, `link_push{device,kind:"project",name}` (a Library folder
    name, resolved like the other `library_*` actions), `link_push{device,kind:"export",path?}`
    and `link_save_export{path,folder?}`. Arguments are checked in Rust before anything reaches
    the helper (device ids `[A-Za-z0-9_-]`, project ids as `.part` names, export names one segment
    not starting with a dot, absolute paths). Off the Mac every one answers
    `{"available": false}` and nothing is spawned.
  - **Helper lifetime:** `link_open` spawns `sc-companion link --state-dir <data>/link
    --cache-dir <data>/link-cache` and sends `browse_start`; nothing else spawns it before the
    sheet opens. `link_close` stops it unless a copy is running or paused; it then stops when that
    copy ends or the pause runs out.
  - **Events:** `link-changed` carries the whole sheet state (`available`, `running`, `browse`,
    `devices`, `pairing{rows,expires_s}`, `pair_error`, the last `projects` and `exports` listing
    per device, `transfer{op,device,id,kind,title,done_bytes,total_bytes,paused}` and the last
    `result`), so the sheet renders from one object; `link-progress` carries the transfer with
    `bps` (at most four a second, as the helper sends them); `library-changed` follows a landing.
    `link_projects` and `link_exports` also answer with their listing (they wait up to 120 s for
    the helper's event). Each phone project gets `on_mac`: `same` when the Library holds that
    `rev` (badge "Already on this Mac", no button), `other` when it holds another copy ("Copy
    Again"), else null; the test is `import::land`'s duplicate rule, read once per listing.
  - **One copy at a time** across pulls, export pulls and pushes, in Rust as in the helper. A
    pull checks `total_bytes × 1.1` against free space before it starts (G.5 step 1) and is
    refused when the project is already here at that `rev`.
  - **Paused:** `pull_failed`/`push_failed` with `background` keeps the transfer and shows
    "Paused: open simple-capture on your iPhone or iPad". It resumes by itself, sending the same
    command, once the device has been seen offline and then online again, for up to 10 minutes
    (G.5 step 6); then it ends as a resumable failure. Other resumable failures offer "Try Again".
  - **A phone video on the Mac** goes to `<data>/link-cache/exports/<random>/` first, and the
    sheet says "Copied “name”. Save it to a folder." with a Save… button. Save… uses the export
    sheet's folder chooser (the `choose_folder` export action, which keeps the folder's
    security-scoped bookmark) and moves the file there under a free name (`name`, `name 2`, …,
    never overwriting), then offers Show in Finder. Downloads not saved are deleted after seven
    days. A pulled project lands in the Library (G.5 step 5); a video is not a project, so it does
    not.
  - **Sending a video:** "Send a video…" opens a new `Desktop::choose_video` panel (MP4, MOV,
    M4V, GIF; the same NSOpenPanel code as `choose_image`). The file is copied (a clone on APFS)
    to `<data>/link-cache/outbox/<random>/` and pushed from there, because the helper inherits the
    app's sandbox, which reaches ~/Movies and the container but not a file granted to the app at
    run time (the reason exports are staged in sandbox.rs). The copy is deleted when the push
    ends. A Library project is pushed from its folder (in ~/Movies).
  - **UI:** the Library footer gets "Copy with iPhone or iPad…" (macOS only, any time) instead of
    the plan's "Copy from iPhone or iPad…", because the sheet now copies both ways; and "Send to
    iPhone or iPad…" for the selected recording (the Library has no context menu; the footer holds
    a selection's actions). The sheet lists paired devices, then per device "Projects" (posters
    through `sc://linkposter/<device>/<id>.jpg`, from the helper's poster cache) and "Videos",
    "Send a video…", progress with Cancel, and the result ("Sent", "Already on your iPhone" or
    iPad by the device's model, "Already on this Mac", or the failure). Denied Local Network says
    where to allow it and never opens System Settings.
  - **Where the D4.3 test is extended:** `import::land` lives in the app binary, which the
    helpers crate cannot depend on, so the land-into-a-temporary-Library run is
    `app/src/link.rs`'s `loopback` test; `crates/helpers/tests/companion_link.rs` keeps testing
    the helper alone.
- **Alternatives:** Landing phone videos straight into the Library folder (they would sit
  beside project folders with nothing listing them); saving through a save panel (no such panel
  in the app; the export sheet's folder chooser and bookmarks already work in the sandbox);
  letting the helper read a picked video in place (it cannot reach run-time grants); separate
  events per helper event (the sheet would rebuild the same state the snapshot carries); keeping
  the helper alive while the sheet is closed (it keeps browsing the network for nothing).
- **Consequences:** The privacy wording (D6.4) is not changed here: it waits on the owner's
  approval of pull request #17, so the About text still says the app has no networking code
  until then. The owner's gate D6 runs DL0 to DL15 on a signed bundle. The bundle's helper is
  arm64 only, like the rest of the macOS build.

## ADR-076: Device link: every device copies with every other (Apple devices)

- **Status:** Accepted (2026-12-03, at the owner's request: "If a device is paired with a
  computer (or if 2 devices are paired or 2 computers are paired) via simple-capture, they should
  be able to transfer between each other – device to pc, pc to device, pc to pc, and device to
  device"; the integrator renumbers this entry if another branch takes the number first).
  Apple devices only (iPhone, iPad, Mac); Windows and Linux keep the `{"available": false}`
  stub. Extends docs/IOS_PLAN.md G.5 and G.6 and ADR-074/ADR-075. Replaces, for the
  `network.server` entitlement only, Part I trap 27 ("Adding `network.server` … the Mac is a
  client; entitlements are frozen until D9"): the owner approved adding it on 2026-12-03.
  Provisional until ★ Gate D6.
- **Context:** In G.5 the phone is always the TLS-PSK server and the Mac always the client;
  pairing hands the phone's key to the Mac only, so the phone can never reach the Mac and two
  Macs or two phones cannot pair at all (a Mac has no camera to scan a QR code). Each device
  already keeps one long-term 32-byte link key and connects to a peer with that peer's key.
- **Evidence:** `swift test --package-path apple/SimpleCaptureKit` (all suites pass; new:
  `MutualPairingTests` 10, `ServeAndEnterTests` 4, `PairingCodeTests` +4, golden bytes for the six
  new or extended messages, the companion's pairing test now checks the Mac offers its own key):
  a typed code pairs both ways and then each side lists the other's projects with the key it
  was handed; a `SCPAIR1` code pairs both ways with a new client; a wrong typed code fails the
  handshake and three failures spend the code (`pairingFailed("wrong_code")`, a later right
  code gets `already used`); a client key or confirmation that was tampered with ends the pairing
  (`bad_key`, nothing saved); a client refuses a `pair_ok` whose sealed key was tampered with
  (nothing persisted); a G.5 phone answering an `SCPAIR1` code in the clear still pairs (one way)
  but a clear key under a typed code is refused; a typed code refuses a `pair` without `epk`;
  the companion serves a Library project (the PNG poster sent as a 480-px JPEG), a Library-root
  video, takes a pushed video and project through `received`/`received_done` (a refusal reaches
  the sender), stops on `serve_stop`; `pair_enter` pairs both ways with a client and the Mac then
  lists that device with the saved key while the device lists the Mac with the handed key.
  `cargo test --locked -p simple-capture-app link::`: the D6 loopback test goes on with
  `link_serve`, a second `sc-companion` (another Mac) lists the Mac's Library and videos,
  fetches a video and pushes a project (landed by `import::land` with
  `imported_from.device_id` = the sender's id) and a video (into the downloads); no key in any
  event. `pnpm --dir ui test` (mock: sharing, a peer connecting, a received video, entering a
  wrong and a right code, a paired Mac). `scripts/mas-check.sh --entitlements` passes with the
  new key required. Loopback only throughout; no test advertises or browses.
- **Decision:**
  - **Topology.** Every device can serve (`LinkServer`) and connect (`LinkClient`). A device that
    shows a pairing code connects; a device that scans or types a code listens in pairing mode
    (TXT `pair=1`), as in G.5. One pairing makes both able to connect to each other later: each
    keeps its ONE long-term link key, hands it to the other sealed, and stores the other's in its
    peer store; a client still connects with the server's key (identity `sc-link-1`), chosen by
    the TXT `id`. Protocol version stays 1; every change below is an optional key or a new
    message, so G.5 peers keep working (unknown keys are ignored; unknown `t` is
    `unknown_type`).
  - **Pairing codes.** `SCPAIR1` QR text stays accepted everywhere. New `SCPAIR2`: ten Crockford
    base32 characters (`0-9A-Z` without `I L O U`; 50 bits; random from the system CSPRNG),
    shown as `XXXXX-XXXXX`, valid 120 s and one use. Typed input ignores case, spaces and dashes
    and reads `O` as `0`, `I`/`L` as `1`. QR text: `SCPAIR2.<10 chars>.<shower id, 8 hex>.<base64url
    UTF-8 name>` (a typed code carries no id or name). TLS for a pairing session: `SCPAIR1` uses
    identity `sc-pair-1` and the 32-byte secret (G.5); `SCPAIR2` uses identity `sc-pair-2` and
    PSK = HKDF-SHA256(ikm: the 10 ASCII characters, salt: `"sc-pair-2 psk"`, info: empty, 32
    bytes). Golden: code `7KQ4MX2D9P` → PSK
    `c68eef8e12dec34505d76058ad5228b4e5bdc648826aa0efd750a2f74a76a36c`.
  - **Key exchange inside the pairing session.** Each side makes an ephemeral X25519 key
    (CryptoKit `Curve25519.KeyAgreement`). Both derive 64 bytes
    `HKDF-SHA256(ikm: X25519 shared secret, salt: SHA-256("sc-pair-2 salt\0" ‖ code secret),
    info: "sc-pair-2 keys\0" ‖ client device id ‖ "\0" ‖ server device id ‖ "\0" ‖ client epk ‖
    server epk)`; the code secret is the 32-byte `SCPAIR1` secret or the 10 ASCII characters; the
    client id is `pair.device_id` (or `mac_id` from a client without one). The first 32 bytes
    seal: AES-256-GCM, combined form (12-byte nonce ‖ ciphertext ‖ 16-byte tag), AAD
    `"sc-pair-2 server key"` or `"sc-pair-2 client key"`. The last 32 confirm:
    HMAC-SHA256(key, `"sc-pair-2 confirm server\0"` or `"…client\0"` ‖ the transcript (client id
    ‖ "\0" ‖ server id ‖ "\0" ‖ client epk ‖ server epk)), checked in constant time. An all-zero
    shared secret is refused.
  - **Messages** (JSON frames as in G.5; base64 is standard base64):

    | Message | Change |
    |---|---|
    | `hello{proto,role,app,device_id?,device_name?,model?}` | `role` is `mac` (the Mac app's helper), `phone` (the iPhone and iPad app) or `peer` (any other client); the ids say who the client is. A G.5 client sends `role:"mac"` and no ids |
    | `hello_ok{…,role?}` | the server's role; absent from G.5 servers (phones) |
    | `pair{id,mac_id,mac_name,device_id?,device_name?,model?,role?,epk?}` | `mac_id` is the first 8 hex digits of the client's id, `mac_name` its name (G.5 names kept); `device_id` must start with `mac_id` (8 to 64 lowercase hex); `epk` is the client's 32-byte X25519 public key |
    | `pair_ok{re,device_id,device_name,model,role?,key?,epk?,sealed?,confirm?}` | when `pair` had `epk`: `epk`, `sealed` (the server's link key) and `confirm` (server side), never `key`; without `epk` (a G.5 client with an `SCPAIR1` code): `key` in the clear as G.5 |
    | `pair_key{id,sealed,confirm}` → `pair_key_ok{re}` | new: the client's own link key, sealed, with the client-side confirmation; only after a sealed `pair_ok`, and only when `pair` had `device_id` |
    | `pair_done{}` | unchanged: sent after the client saved the server; the server then records the client (both ways when it got `pair_key`) |

    A server listening with a typed code answers a `pair` without `epk` with
    `error bad_request` and keeps the code. A `pair_key` whose confirmation or seal does not
    check out gets `error bad_request` and the connection closes; nothing is saved. A client
    refuses a `pair_ok` whose confirmation or seal does not check out, and one that sends `key`
    in the clear under a typed code.
  - **Spending a code.** The first `pair` spends it (G.5). With a typed code the listener also
    gives up after 3 failed TLS handshakes (`LinkServer.Configuration.maxFailedPairingHandshakes`),
    each being one online guess; it then reports `wrong_code`. A secret (`SCPAIR1`) code has no
    such limit, since 256 bits cannot be guessed and other Macs' tries must not end it.
  - **Threat model.** Passive: someone on the network records the pairing session and later
    guesses the code offline (2^50 work against the TLS-PSK Finished message; TLS_PSK has no
    forward secrecy, so the recorded session can then be decrypted). They see `epk`s, `sealed`
    and `confirm`, but not the X25519 shared secret, so they learn neither long-term key. Active:
    an attacker must complete the TLS handshake with the code's PSK while the code is live —
    within 120 s, before the real device spends it, with at most 3 tries against the listener
    (each 2^-50). Pretending to be a listener (advertising `pair=1`) lets the attacker capture the
    shower's handshake for an offline guess, but by the time 2^50 guesses are done the code is
    spent or expired; and even a MITM that knew the code would need it inside HKDF too (salt) and
    could not read keys sealed to the honest side. Long-term keys never cross a session protected
    only by the code. Not covered (as G.5): a device that keeps a key after being forgotten can
    still connect while the other device serves, until that device replaces its key; there is
    no forward secrecy for normal sessions.
  - **Peer stores** keep `{device_id, device_name, model, key, role?}` (`role` is new and
    optional; old files read as before, as phones). On the Mac, `peers.json` is still read and
    written only by `sc-companion`, which now also keeps `device_id` (32 hex, starting with the
    existing `mac_id`) and `link_key` (32 random bytes, mode 0600) in its state folder, made once.
  - **Library API** (SCLink, for the phone app): `PairingCode` (`generate(shownBy:name:)`,
    `parse(_:)` for both QR forms and typed text, `text`, `typed`, `form`, `psk`, `pskIdentity`,
    `isShort`); `LinkBrowser` (unchanged, usable on iOS; `Service.id`, `.pairing`);
    `LinkClient.Options.identity`; `LinkClient.pair(at:code:ownIdentity:ownKey:options:handshakeTimeout:persist:)`
    (the old `pair(at:code:options:…)` pairs one way); `PairedPeer.role`/`.bothWays`;
    `LinkServer.Mode.pairing(code:)` (`.pairing(secret:)` kept: it takes an `SCPAIR1` secret or an
    `SCPAIR2` code's `secret`, so `.pairing(secret: code.secret)` works for either);
    `DeviceInfo.role`; `Peer.role`; `PeerStore.removeAll()`; server events
    `identified(ConnectedPeer)`, `pairedBothWays(Peer)`, `pairingFailed(String)` (the old
    `paired(macID:macName:)` now means one way); `LinkReceiver.land(kind:name:staged:from:)`
    (defaults to the old method).
  - **`sc-companion link`** (G.6 additions). Commands: `pair_enter{code,mac_name?}` (listen
    with a typed or QR code), `serve_start{library_root,exports_dir,staging_dir,device_name?}`,
    `serve_stop`, `received_done{id,name?,already?,code?,message?}`. `pair_begin` now shows an
    `SCPAIR2` code and pairs both ways. Events: `pair_code{code,expires_s}` (`XXXXX-XXXXX`)
    replaces `pair_qr`, which had the QR module rows;
    `pair_waiting{name,expires_s,port}`; `paired` gains `both_ways`; `pair_failed` codes
    `bad_code`, `wrong_code`, `bad_key`, `unsupported`, `listen_failed` besides `expired`,
    `canceled`, `internal`; `devices[]` gain `role`; `serving{on,port?}`, `serve_failed{code,message}`,
    `peer{state:"connected"|"disconnected",role?,device?,name?,model?}`,
    `received{id,kind,name,staged,device?,device_name?}` (the helper waits up to 240 s for
    `received_done`, whose result or error goes back to the sender in `put_commit_ok` or
    `error`). Test hooks: `SC_LINK_LOOPBACK=1` (also on with `SC_LINK_ENDPOINT`) serves and
    listens for pairing on 127.0.0.1 without Bonjour; `SC_LINK_SERVE_PORT`. The Mac never lists
    or pairs with its own service. `sc-link-fixture --pair-code CODE` listens with a typed code.
  - **What a Mac serves:** its Library (`DirectoryProjectProvider` over the `.sc` folders in the
    Library root, G.5 file rules; the Mac's `thumbs/poster-v1.png` is sent as a JPEG at most 480 px
    wide) and, as exports, the videos directly in the Library folder, which is where exports land
    by default; videos exported to other folders are not offered (the helper's inherited sandbox
    cannot reach run-time grants, ADR-075). Chosen over a separate "Shared videos" folder (a new
    place people would have to learn to copy into) and the export cache (holds nothing the person
    exported). Pushes are staged in `<Library>/.sc-incoming/link-staging` (same volume, so a
    project lands with one rename; the Library listing skips it).
  - **Mac app.** Actions `link_serve{on}` and `link_pair_enter{code}`; `link-changed` gains
    `sharing{on,active,port,peer,error}`, `pairing.mode` (`show` with `rows` and `code`, or
    `enter` with `name`) and results with `op:"receive"` (`kind`, `from`, and `dir` or `path`).
    The helper advertises only while the sheet is open and the switch is on; the switch starts
    off at every launch and is never turned on by the app; closing the sheet stops serving. A
    received project lands with `import::land` (origin: the sender's `device_id` from its
    `hello`, `rev` of the staged files; "Already on this Mac" answers `already`); a received
    video moves to `<data>/link-cache/exports/<random>/` with Save…, as a fetched one (ADR-075).
    The pairing code shown on screen passes through Rust and the web UI by design (a person
    reads it); it is never logged, and keys still never leave the helper. The UI says "Your
    devices", "Pair a Device…", "Enter a Code…", "Let other devices copy with this Mac" and
    "Connected to <name>"; the footer buttons become "Copy with Your Devices…" and "Send to
    Another Device…" (replacing ADR-075's iPhone-only labels).
  - **Entitlements and wording.** `com.apple.security.network.server` in
    `app/macos/entitlements.plist` and `entitlements.appstore.plist` (owner-approved);
    `scripts/mas-check.sh --entitlements` now requires it and `network.client`. The helper keeps
    exactly `app-sandbox` + `inherit` (an inheriting helper may have no other keys; it gets
    `network.server` from the app). `NSLocalNetworkUsageDescription` becomes "simple-capture uses
    the local network only to copy recordings between your own devices." The D6.4 privacy
    wording is unchanged.
- **Update (2026-12-03, owner):** No QR codes anywhere. Pairing is by the typed `SCPAIR2` code
  only: the Mac's "Pair a Device…" shows `XXXXX-XXXXX` with the countdown and nothing else, and
  nothing generates or draws a QR code (the helper's `QRMatrix` and the sheet's QR drawing are
  gone; `pair_qr` became `pair_code{code,expires_s}`). Parsing still accepts `SCPAIR1` and
  `SCPAIR2` QR *text*, so a code pasted or received from an older build keeps working, and the
  `SCPAIR1` server path stays for G.5 clients. The phone app takes the code by typing it
  ("Enter a Code") instead of scanning.
- **Update (2026-12-03, owner, ADR-081):** "Keep sharing while simple-capture is open" (ADR-078)
  is on by default, so the Mac serves from launch unless the person turned it off; the switch is
  on at launch for them, and the Local Network prompt can appear at first launch (explained in
  the recorder and in Permissions). Trap 29 is replaced for that case.
- **Alternatives:** A separate key per pair (more state and a key choice per connection; the
  owner asked to keep one long-term key); a PAKE such as SPAKE2 or CPace (not in CryptoKit, so a
  new dependency; the X25519-under-the-code design gives the same protection against offline
  guessing of recorded sessions for this short-lived, one-use code); sending keys under the
  code's TLS session alone (a recorded session plus 2^50 offline work would reveal both keys);
  longer typed codes (worse to type; 50 bits with 120 s, one use and 3 tries is far beyond
  online guessing); the showing device listening instead (would change G.5's roles for phones
  already shipped in development); serving whenever the app runs (unprompted Local Network
  alerts, trap 29).
- **Consequences:** The iOS repo adopts this after `just engine-bump`: it switches on the new
  server events (its exhaustive `switch` over `LinkServerEvent` stops compiling until it does),
  keeps a `PeerStore` of Macs and phones with keys, shows and takes typed `SCPAIR2` codes, and runs
  a `LinkClient` and `LinkBrowser` to reach paired devices. A G.5 phone cannot scan the new Mac's
  code (it parses only `SCPAIR1`) until it is updated. Owner gate D6 adds DL16 to DL22; App Store
  review notes may need to mention that the Mac app listens on the local network while sharing
  is on.

## ADR-077: Sending with AirDrop and the share sheet

- **Status:** Accepted (2026-12-03, at the owner's request for an everyday path that needs no
  pairing; the integrator renumbers this entry if another branch takes the number first). Apple
  devices only; Windows and Linux answer the share actions with `{"available": false}` and do
  not declare the type. Adds to D5 ("Add from folder…") and ADR-076; replaces nothing in the
  plan. Provisional until ★ Gate D6.
- **Context:** The device link (G.5, ADR-076) needs pairing and the app open on both sides.
  AirDrop, Messages and Mail already move files between the owner's devices, but a `.sc`
  project is a folder: Finder shows its insides, AirDrop sends a folder that nothing claims, and
  the app has no way to be handed one.
- **Evidence:** `cargo test --locked -p simple-capture-app document::` (a package as AirDrop
  leaves it in a Downloads folder lands in a temporary Library with its id, the original stays,
  a second open answers "Already on this Mac" and adds nothing, no free space is refused; only
  `.sc` packages among opened paths are taken; share arguments are checked; the bundle plist
  declares the type); `scripts/mas-check.sh --entitlements` now also checks
  `app/macos/Info.bundle.plist` (and fails when the rank is not `Owner`), and the built-bundle
  check checks the same keys in `Contents/Info.plist`; `pnpm --dir ui test` (Share… is macOS
  only in the Library footer and the export toast, the mock records what was shared, the
  opened-package message). What AirDrop, Finder and the share menu then do is the owner's
  manual check (DL23 to DL27).
- **Decision:**
  - **The type.** `app/macos/Info.bundle.plist` exports UTI `com.simplecapture.project`,
    description "simple-capture project", conforming to `com.apple.package` and
    `public.composite-content`, extension `sc`; and declares a document type for it (role
    `Editor`, `LSHandlerRank` `Owner`, `LSTypeIsPackage`). Finder then shows a `.sc` as one item,
    AirDrop and Messages send it as one item, and double-clicking it or AirDrop's "Open" hands it
    to simple-capture. The iPhone and iPad app exports the identical declaration (iOS repo).
  - **Opening a package.** Tauri's `RunEvent::Opened` (AppKit's open-documents call) gives the
    paths; packages that arrive before the app is ready wait until `Ready`. Each `.sc` package
    is copied into the Library by the "Add from folder…" path (`import::import_folder`: through
    `.sc-incoming`, checked, renamed in; `total × 1.1` must fit; never overwritten; "Already on
    this Mac" for the same copy; a fresh id for a different copy of the same project). The
    original stays where it was (AirDrop leaves it in ~/Downloads). Then `library-changed`,
    `library-opened{dir}` or `library-opened{path,error}`, and the Library window is shown (the
    person opened a document, so the app coming forward is expected). A document opened through
    Launch Services is readable by the sandboxed app for that launch, so ~/Downloads needs no
    new entitlement.
  - **Share….** App actions `library_share{name,window,x,y}` and `share_file{path,window,x,y}`
    show AppKit's `NSSharingServicePicker` (AirDrop, Messages, Mail and the person's share
    extensions) for the project folder or the exported file, under the clicked button (`x,y` in
    window points from the web view; `window` is `library` or `editor`). It goes through
    `app/src/objc.rs` (no new dependency), on the main thread, and calls only
    `showRelativeToRect:ofView:preferredEdge:`: nothing is activated or made key beyond the
    menu the person asked for. The exported file's folder is opened to the process first
    (`sandbox::reach_export_folder`, as Show in Finder does). Buttons: "Share…" in the Library
    footer for the selected recording and in the editor's "Exported …" toast, macOS only.
  - Videos sent to an iPhone with AirDrop go to Photos, which is iOS's own behaviour for movie
    files; no app code is involved.
- **Alternatives:** Zipping a project before sending (an extra file the receiver must unpack,
  and a copy of every take); a Share extension of our own (a new target and signing work for
  what the system picker already does); Tauri's `fileAssociations` config (it writes the same
  Info.plist keys, but the bundle plist already holds every other macOS key, and mas-check reads
  them there); `LSHandlerRank` `Default` (another app could take `.sc`, which no other app
  uses).
- **Consequences:** The iOS repo adds the identical `UTExportedTypeDeclarations` and document
  type and opens packages the same way (copy in, never overwrite). A `.sc` folder written by
  an older build shows as a package as soon as this build is installed (Launch Services reads
  the type from the app). App Store review sees a document-based handler for its own type
  only.

## ADR-078: Mac review: one vocabulary, visible videos, pairing without typing, kept sharing

- **Status:** Accepted (2026-12-03, from the owner's request for a general review so the Mac and
  iPhone apps feel like one product with smooth device communication; the iOS side is the iOS
  repo's ADR-063). Extends ADR-075, ADR-076 and ADR-077. Does not change ADR-076's default
  (serve only while the sheet is open, off at every launch); the new "Keep sharing" choice is
  off unless the person turns it on. The integrator renumbers this entry if another branch takes
  the number first. Provisional until ★ Gate D6.
- **Context:** A video another device sent landed in the app's cache with a Save… button and
  was swept after seven days, so the sender saw "Sent" and the Mac user could not find it. The
  Mac said "Copy to Mac", "Pair a Device", "Copy with Your Devices" where the phone says "Your
  Devices", "Show a Code", "Copy Here", and its instructions named phone screens that no longer
  exist. Pairing two devices that both have simple-capture still meant typing ten characters
  on the Mac, although the phone can AirDrop the code. And the Mac could only be reached while
  its sheet was open.
- **Evidence:** `cargo test --locked -p simple-capture-app link:: document::`:
  `land_video` (free names, identical content is "already", never overwritten), the
  "Keep sharing" preference (off when never chosen or unreadable, remembered), `.scpair` files
  (written as the phone writes them, one at a time, names made safe; only small `.scpair` files
  among opened paths; empty ones refused; not mistaken for projects), and the D6 loopback run
  (a fetched video lands in the Library folder, fetching it again is "already", Save… moves it
  out under a free name; a received video lands in the Library folder; "Keep sharing" outlives
  the sheet, is saved, and stops the helper when turned off with the sheet closed).
  `swift test` (the companion's `pair_code` carries the code text and name that parse back to
  the same code). `pnpm --dir ui test` (no old wording left in the sheet or `appinfo.ts`; Send
  Code with AirDrop needs a shown code; Keep sharing turns sharing on and is turned off with
  it). `scripts/mas-check.sh --entitlements` checks the new type.
- **Decision:**
  - **Videos from other devices are in the Library folder.** A received video (push) and a
    fetched one ("Copy Here") land in the Library folder, the folder this Mac already offers to
    other devices as its videos (ADR-076): under its name, or `name 2` and so on; a file there
    with identical content means "already there" (the sender is told so, and nothing is
    duplicated). `library-changed` follows. The result offers Show in Finder (the Desktop
    reveal, no activation beyond Finder's) and Save…, which moves it to a chosen folder as
    before. The cache is only a staging place for a fetch in progress.
  - **One vocabulary with the phone:** the hub is "Your Devices" (footer "Your Devices…"),
    sending one item "Send to Device…", fetching "Copy Here", showing a code "Show a Code…",
    entering one "Enter a Code…", the switch "Let Other Devices Copy with This Mac", sharing
    "Share…". Instructions name the phone's path "Settings › Your Devices › Enter a Code" (or the
    Library's Your Devices button); an offline phone reads "Open simple-capture on your iPhone
    with Your Devices on".
  - **Pairing without typing.** `app/macos/Info.bundle.plist` exports
    `com.simplecapture.pairing` (conforms to `public.data`, extension `scpair`, "simple-capture
    pairing code") with a Viewer/Owner document type. The file's UTF-8 text is the `SCPAIR2`
    code text (`SCPAIR2.<10 chars>.<id>.<name>`), exactly as the phone writes it. Opening one
    (AirDrop's Open, or a double-click) shows the Library, opens Your Devices (`link-show`) and
    starts "Enter a Code" with it (`pair_enter`); a file that cannot be read says so there. Show
    a Code… offers "Send Code with AirDrop…": the helper's `pair_code` now also carries `text`
    and `name`, Rust writes `<cache>/pairing/Pair with <name>.scpair` (one at a time) and shows
    the share menu for it (`link_share_code`, the ADR-077 picker). Enter a Code… is a normal
    text field that takes a pasted code (Universal Clipboard) or a whole `SCPAIR2…` text.
  - **"Keep sharing while simple-capture is open"** (`link_keep{on}`): a checkbox under the
    switch, off by default, remembered in `<data>/link-prefs.json`. While on, closing Your
    Devices does not stop serving, and at the next launch the app starts serving by itself;
    turning the switch off turns it off too. Reasoning: ADR-076 and trap 29 keep the Local
    Network prompt away from anyone who never asked for the link, which still holds, because
    nothing serves at launch unless this person chose it after already allowing Local Network
    access in the sheet; for that person, a Mac that disappears whenever the sheet closes makes
    "copy from my phone to my Mac" fail at the moment they try it. Whether it should be the
    default is the owner's call (asked in docs/STATUS.md).
- **Update (2026-12-03, owner, ADR-081):** "Keep sharing while simple-capture is open" is on by
  default: on when `link-prefs.json` is missing or unreadable, off only after the person turns it
  (or the switch) off. The question in docs/STATUS.md is answered.
- **Alternatives:** Received videos in a new "From your devices" folder (another place to learn,
  and the Mac would not offer them back to other devices); keeping Save… as the only way out of
  the cache (the reason videos got lost); a QR code for pairing (the owner declined, ADR-076
  Update); serving at every launch by default (prompts people who never asked for it).
- **Consequences:** The iOS repo already uses this vocabulary and writes `.scpair` files.
  `MANUAL_TEST.md` DL28 to DL33 cover the owner's checks. Videos already in the cache from
  earlier builds stay there with Save… until swept.

## ADR-079: Captions in the Mac editor: details the plan leaves open

- **Status:** Accepted (2026-12-03, docs/IOS_PLAN.md D7.3 and D7.4; the integrator renumbers this
  entry if another branch takes the number first). Provisional until ★ Gate D7. Extends G.6 with
  one helper command; replaces nothing in the plan.
- **Context:** D7.3 names `captions_status`, `captions_generate` (events `captions-progress`,
  `captions-ready`), `captions_apply` and `captions_remove`, and a panel with "Download from
  Apple". ADR-073 left the download without a helper command (G.6 names only `transcribe` and
  `locales`), and the plan does not say how the panel learns the languages, whether Generate also
  places the captions, which caption look the Mac uses, or how `SC_CAPTIONS_FAKE` is honoured.
- **Evidence:** `cargo test --locked -p simple-capture-app captions::` (7 tests on all three OSes,
  synthetic `.sctrk` mic and `SC_CAPTIONS_FAKE` through `Recognizer::choose`: generate writes and
  deletes `thumbs/speech-mic.wav` and caches `thumbs/transcript-v1-mic-en-US.json`, apply makes two
  captions, two applies undo in two steps back to the previous document, an edited caption keeps
  its `caption` key, remove and its undo, a cut offers Regenerate and the cache re-places without
  a recognizer, the WAV is 16 kHz mono 16-bit integer PCM in recording time, a phone-made caption
  reads as captioned); `swift test --package-path apple/SimpleCaptureKit` (`download` with a fake
  recognizer: progress lines, installs once, then `transcribe` works; failures);
  `pnpm --dir ui test` (mock: download, generate, apply, edit keeps the key, regenerate from the
  saved transcript, remove; wording; the button is Mac-only and the download has one caller).
- **Decision:**
  - **Helper:** `sc-companion download --locale L` runs `Transcriber.download` (AssetInventory
    reservation and installation request), prints `{"progress":F}` lines (0 to 1), and ends with
    `{"ok":true,"locale","installed"}` or the ADR-073 failure line. The app runs it only from
    `captions_download`, which only the panel's Download from Apple button calls.
  - **Actions** (`editor` command): the plan's four plus `captions_locales` (runs
    `sc-companion locales`: `{"supported":true,"locales":[{"id","installed"}]}`, or
    `{"supported":false,"message":"Captions need macOS 26 or later."}` when the helper answers
    `unsupported`) and `captions_download{locale}`. `captions_generate{locale,track?}` writes the
    WAV (every track of the chosen kind mixed, recording time 0 to the recording's length),
    runs `transcribe` with `--out thumbs/transcript-v1-<track>-<locale>.json.part`, validates and
    caches the transcript under the locale the helper returns, deletes the WAV and the part file
    (on failure too), and answers like its `captions-ready` event
    (`{"kind":"generate","ok","locale","track","words"}` or `ok:false` with `error`); it does not
    change the document. The panel then calls `captions_apply{locale,track}`, which places the
    cached transcript (one sealed `History` commit) and emits `editor-doc`. Regenerate is
    `captions_apply` when a transcript for the language is cached, else Generate.
    `captions-progress` carries `{"stage":"reading"|"recognizing"|"downloading","fraction"?}`.
    One recognition or download runs at a time. Off the Mac every `captions_*` action answers
    `{"available": false}` and the editor shows no Captions… button.
  - **Look:** the same as the iPhone and iPad app (sc-mobile `captions.rs`): Inter 700 at 60 px
    (1080p), white on per-line 60 % black boxes, centre at (0.5, 0.86), the `words`
    in-animation timed so the last word appears when it is said.
  - **Test hook:** `SC_CAPTIONS_FAKE=<transcript.json>` is read in debug builds only; release
    builds always use the helper. With it, `locales` lists the file's locale as installed,
    `download` succeeds at once, and `transcribe` returns the file's words under the requested
    locale.
  - **Panel** (`CaptionsPanel.svelte`, beside Remove Silences…): the iPhone app's wording with
    "this Mac" for "this device"; language names from `Intl.DisplayNames`; the default language is
    the stored captions' language, else the Mac's, else the same language in another region,
    else en-US.
- **Alternatives:** Generate placing the captions itself (the plan lists `captions_apply`
  separately, and placing after recognition finishes uses the clips as they are then); a
  long-running helper process for speech (the one-shot commands of ADR-073 suffice); downloading
  inside `transcribe` (trap 32 forbids it); writing the WAV to the app container instead of the
  project's `thumbs` (G.7 names `thumbs`, and projects live in `~/Movies`, which the helper's
  inherited sandbox reaches).
- **Consequences:** Whether a model reserved by `sc-companion download` stays reserved for later
  `transcribe` runs of the same signed bundle is shown only by the owner's Gate D7 (CP1, CP2), on
  macOS 26 with the real model; the agent never downloads a model. PRIVACY gains a Captions
  paragraph; its network wording (D6.4) is unchanged.

## ADR-080: Camera takes: more selfie recordings, recorded in the editor

- **Status:** Accepted (2026-12-03, from the owner's request: "you should be able to record
  additional selfie/camera recordings in the edit screen … having multiple, possibly cut and
  placed selfie recordings should be 100% possible on both MacOS and iOS. The same isn't
  necessary for screen recordings."). Extends the unlinked camera lane (`camera_edl`) and the
  phone's "Add yourself afterward" (iOS G.1 `add_tracks`). This is the spec the iOS repo mirrors.
  The integrator renumbers this entry if another branch takes the number first. Live camera
  capture from the editor is an owner gate item (MANUAL_TEST CT1 to CT14).
- **Context:** A project had one camera: the `camera` track recorded with the screen (or added
  once on the phone), placed by the first overlay, and, once unlinked, cut and moved on its own
  lane. Takes recorded later cannot share the recording's clock: they are recorded while the
  edited timeline plays, through cuts, speed changes and moved clips, so no single offset maps
  them into recording time, and they can run past the recording's end.
- **Evidence:** `cargo test -p simple-capture-core takes::` (16: a take over the middle, at the
  end, past the end, in a project without a camera; a later take overwriting an earlier one;
  split, slide, trim to the take's own length, duplicate, speed and delete of take clips; a range
  cut through a take; linking refused until the takes are gone; one undo step; JSON shapes that
  are optional and round-trip; importing under fresh ids, rollback on a failed move;
  `add_camera_take` saving the project and refusing a take past the end without moving a file;
  a camera-only recording turned into a take; silence and captions leaving take clips alone).
  `cargo test -p simple-capture-player --test takes` (each camera clip shows its own camera at
  its own time, a deleted take leaves a gap, a take's microphone plays only under its clips,
  take microphones stay silent while linked, a project whose only sound is a take still has
  sound). `cargo test -p simple-capture-record --test camera_take` (a synthetic camera-only
  recording in `.takes/` added to a recorded project: files moved, readable, on the lane).
  `cargo test -p simple-capture-app editor_take:: editor_media::` (timing, paths).
  `pnpm --dir ui test` (`takes.test.ts`: take numbering, the overlay at the playhead, the mock's
  take flow).
- **Decision:**
  - **A take is its own clock.** A take is a camera track recorded after the recording, plus
    the microphone recorded with it. Its times (`first_sample_offset_ns`, its clips'
    `src_in_rec_ns`/`src_out_rec_ns`, its overlay's keyframes) count from the take's own zero
    (the start of the take recording), not the recording's. Exported, copied and phone projects
    carry them unchanged.
  - **Project format (version 1, optional fields only):**
    - `Track.take: string?` — on a take's camera track (its own id) and on the microphone
      recorded with it (the camera track's id). Absent on every other track.
    - `Clip.source: string?` — on the camera lane, the take a clip plays (its camera track id);
      absent plays the recording's own camera. Screen-lane clips never have it.
    - Each take has its own overlay in `camera_layout.overlays`: `{ "id": "<take id>",
      "track_id": "<take id>", "keyframes": [...] }`, appended after the recording camera's,
      keyframes in the take's time. Its first key copies the placement in effect where the take
      was put (else the recording camera's first key, else `CameraKey::default_placement`),
      at `t_rec_ns: 0`, visible.
    - The recording's own camera is the track of the first overlay that is not a take's (in a
      project without takes, `overlays[0]`, as before).
    - Ids: the take's camera is the first free of `camera-2`, `camera-3`, …; its microphone the
      first free of `mic-2`, `mic-3`, … (free: no track uses it and no `tracks/<id>.<ext>`
      exists). Files move to `tracks/<id>.<ext>`.
    - Older builds keep the new keys through `extra` and play the first overlay's camera at the
      clips' times (wrong pictures for take clips, nothing lost).
  - **Edit op (`EditOp`, JSON `op: "add_camera_take"`):**
    `{ "op": "add_camera_take", "track_id": "camera-2", "at_tl_ns": 12000000000,
    "src_in_rec_ns": 85000000, "src_out_rec_ns": 30085000000, "key": CameraKey? }`.
    It unlinks the camera first (a copy of the screen's clips when the recording has a camera,
    an empty lane when it has none), then puts one clip `source: track_id` on the camera lane at
    `at_tl_ns`, cut short at the end of the timeline, **overwriting** whatever camera was in that
    span (clips across its edges are cut; pieces under 10 ms go; nothing ripples; the screen and
    the timeline's length never change), and adds the take's overlay if it has none. Refused when
    `track_id` is not a take, when `at_tl_ns` is within 10 ms of the end, or when less than 10 ms
    of the take is left. It is one undo step; undo leaves the take's tracks and files in the
    project (unreferenced and silent), and redo puts it back.
  - **Every camera-lane edit works on take clips** unchanged (`split`, `trim`, `delete_clips`,
    `slide_clip`, `duplicate`, `set_speed`, `set_muted`, copy/cut/paste, `delete_range(s)`): the
    clip's `source` rides along. `trim` of a take clip's end stops at the take's length.
    `set_linked{linked:true}` is refused while a visible camera clip has a `source` ("delete them
    to link the camera to the screen again"). Placement edits (`set_camera_key`,
    `delete_camera_key`, `set_camera_static`) name the take's overlay id and use take time.
  - **`Limits`** (the facts edits are checked against) now has `takes: {camera track id:
    length}` from `Limits::of(project, rec_len)` / `Limits::for_project(project, doc)`, and is no
    longer `Copy`: `apply(doc, op, &limits)` and `History::apply(op, &limits, coalesce)` take it by
    reference.
  - **Picture:** the player (`TimelineVideo`, hence the preview, thumbnails' renderer and every
    export) shows, at each moment, the camera of the camera-lane clip there: its `source` track
    (or the recording camera) at the clip's time, placed by that track's overlay.
    `Composed.camera_overlay` and the editor's `editor-frame.camera_overlay` say which overlay.
  - **Sound:** a take's microphone plays only under the camera-lane clips of that take, at the
    clip's time, speed and mute, with the usual cut fades; the recording's own microphones play
    only under clips without a `source`. While linked, take microphones never play. So
    overlapping takes never double: one clip holds each moment of the lane.
    `audio_track_ids(project)` lists the recording's own audio only (loudness, silence finding);
    `has_audio(project)` says whether anything can be heard (export).
  - **Silence finding and captions** count the recording's sound only: a take clip is never
    quiet (no cut is suggested where a take plays), and the recording microphone's words are not
    placed under take clips. The captions fingerprint adds a take clip's `source` (projects
    without takes hash as before). Captioning a take's own microphone is not offered: the Mac
    captions (ADR-079, `app/src/captions.rs`) pick and mix only the recording's own tracks.
  - **Waveforms and thumbnails:** `thumbs/peaks-take-<id>-v1.bin` (`sc://peaks/take-<id>`) and
    `thumbs/k-<id>-<step>-<i>.png` (`sc://kthumb/<id>/<step>/<i>.png`, event
    `editor-media.take_thumbs{take,…}`), in the take's time; the recording's microphone waveform
    leaves take microphones out.
  - **Shared engine entry points (crates/core/src/takes.rs):**
    - `NewTake { camera: Track (kind camera), camera_from: PathBuf, mic: Option<(Track,
      PathBuf)>, t0_rec_ns, end_rec_ns }` — the take as recorded; tracks keep their recorded
      `first_sample_offset_ns`, codec, video/audio info and health; `t0_rec_ns` is the take time
      at which the timeline started being heard (the clip's start), `end_rec_ns` where it stopped.
    - `import_take(&mut ProjectV1, dir, &NewTake) -> ImportedTake { camera_track, mic_track }`:
      moves the files under fresh ids, appends the marked tracks; does not save; a failed move
      puts back what moved. For a session that keeps an undo history (the Mac editor, the phone
      editor): import, set `limits.takes`, then apply `take_op(&imported, &take, at_tl_ns, key)`
      through `History::apply`, and reopen playback with the new project.
    - `add_camera_take(dir, &NewTake, at_tl_ns, key) -> ImportedTake`: for a project no editor
      has open — load (state finalized or recovered), import, apply the op to `timeline_doc`,
      save; not undoable; on any failure the files go back and `project.json` is unchanged. The
      phone's "Add yourself afterward" becomes `add_camera_take(dir, take, 0, Some(key))` with
      `t0_rec_ns` from its G.3 timing (host time the clip started playing minus the take
      recording's start), replacing the `camera`-must-not-exist refusal.
    - `from_camera_recording(rec_dir) -> NewTake`: a finished camera-only recording (the
      recorder with `SourceSpec::Camera`) as a take: its first picture track becomes the camera
      (kind camera, its segment's device), its first microphone the sound, `t0_rec_ns: 0`,
      `end_rec_ns` its length.
  - **Mac editor:** "Record Camera…" in the timeline bar opens a panel (camera, microphone or
    None, "Play the video's sound (use headphones…)", off by default). Record starts a
    camera-only recording into `<project>/.takes/` through the normal recorder and its permission
    checks (`take_start`, returns once the camera and microphone deliver), counts down 3-2-1,
    then plays the timeline from the playhead, muted unless chosen (`take_roll`, which records
    the host time at which playback is first heard). Stop, Space, pause, or the end of the
    timeline stop it (`take_stop`): the take is imported and placed at the playhead where it
    started, as one undo step, the project is saved, and `.takes/` is removed. Cancel (or Escape
    during the countdown, closing or switching projects) discards it. Edits, seeks and play are
    refused while a take records. No window is brought forward. The camera lane colours and
    labels each take ("Take 1", "Take 2", …, in the order added); the Camera tab edits the
    placement of whichever camera shows at the playhead; the Audio tab lists "Take N
    microphone" for each take's volume and mute.
- **Alternatives:** Placing takes in recording time with an offset (breaks as soon as the
  timeline has cuts, speed or moved clips, and takes past the end have no recording time);
  one overlay for the whole lane (its keyframes are in one clock, and takes have their own);
  a lane per take (more UI, and two cameras at once is not asked for); inserting a take with a
  ripple (would move the screen; the request is to place selfies over the video); undoable track
  removal (track files outside the undo history are simpler and nothing is lost).
- **Consequences:** The iOS repo ports `add_tracks` onto `add_camera_take` and adds the same
  editor action after its `engine-bump`; its `Clip`/`Track` literals gain `source: None` /
  `take: None`, and its `Limits` use changes to `&Limits`. Take files stay in the project after
  their clips are deleted (no garbage collection). Sync between the take and the timeline is
  measured from when playback is first heard; drift over long takes and Bluetooth output latency
  are owner checks (CT6, CT13).

## ADR-081: Handoff between the Mac and the phone; sharing kept by default

- **Status:** Accepted (2026-12-03, the owner's decisions of that day; ADR-079 and ADR-080 are
  taken by the captions and camera-takes branches, the integrator renumbers if needed). Apple
  devices only; Windows and Linux do nothing. Replaces, for kept sharing, docs/IOS_PLAN.md trap 29
  ("spawn on `link_open` only") and ADR-078's "off by default". Provisional until ★ Gate D6.
- **Context:** The owner wants the iPhone's "Send to Device" to find the Mac without anyone
  opening Your Devices, and "Continue on Mac" (and on iPhone) for a project open in the editor.
  Tauri does not expose `application:continueUserActivity:restorationHandler:`; tao's app delegate
  (`TaoAppDelegateParent`) implements it for web links only and returns NO for other types.
- **Evidence:** `cargo test --locked -p simple-capture-app handoff:: link::` (the `userInfo`
  builder and parser, the Library lookup, the receiving rules with a fake link: in the Library →
  open; paired → pull then open, "Already on this Mac" meanwhile → open that, failed pull → no
  extra message; not paired → the message, nothing pulled; the built helper's `identity`; the
  bundle plist's `NSUserActivityTypes`; the loopback run asks `paired` for a listed and an
  unknown device and `wait_pull` returns the landed folder; "Keep sharing" on when never chosen
  or unreadable); `swift test --package-path apple/SimpleCaptureKit` (`identity` made once and
  carrying only the id and name; paired devices listed as soon as browsing reports a state);
  `pnpm --dir ui test` (kept sharing in the mock, the one-time note, the message shown in the
  sheet). What Handoff itself does needs a signed bundle (manual HO1 to HO5).
- **Decision:**
  - **Kept sharing by default.** `load_keep` answers true unless `link-prefs.json` says false. At
    launch the app spawns `sc-companion link`, browses and serves (`link_autostart`, after the
    first-launch recorder window is up). The Local Network prompt can therefore appear at first
    launch; the recorder shows a one-time note (`SHARING_NOTE`, while sharing is kept; new action
    `link_status`, which starts nothing) and Permissions has a line (`LOCAL_NETWORK_WHY`). Denied
    access stays quiet: macOS never asks again, serving fails or finds nobody, Your Devices shows
    its denied state, and nothing retries. `NSLocalNetworkUsageDescription` is unchanged.
  - **The activity (the contract both apps implement).** Type `com.simplecapture.project`,
    declared in `NSUserActivityTypes` of the bundle plist. `title` = the project title.
    `userInfo`, every value a string:

    | Key | Value |
    |---|---|
    | `project_id` | `project.json` `id`; 1–64 of `A-Z a-z 0-9 - _` (required) |
    | `folder` | the `.sc` folder name, one path segment (sent; optional when read) |
    | `title` | the project title (falls back to the folder name without `.sc`) |
    | `device_id` | the advertising device's link device id, lowercase hex (a Mac's is 32 digits; readers accept 8–64) (required) |
    | `device_name` | the advertising device's name as the link shows it |

    `isEligibleForHandoff` true; not eligible for search or public indexing. Advertised
    (`becomeCurrent`, and attached to the editor window so AppKit makes it current again when
    that window is key) while a project is open in the editor; invalidated when the editor
    closes or another project opens. Unknown keys are ignored when read.
  - **Receiving.** (1) A Library project whose `id`, else whose `imported_from.project_id`,
    equals `project_id` opens in the editor (several: the advertised folder name first, then the
    newest). (2) Otherwise, when the sender is a paired device (in the helper's `devices`, waiting
    up to 10 s for the list and for it to come online), Your Devices opens over the Library and
    the project is pulled with the existing link pull (the sender is in front and serving) and
    landed by `import::land`, with the sheet's progress; then it opens. A pull answered "Already
    on this Mac" opens the Library's copy. (3) Otherwise Your Devices opens with "Pair <device
    name> in Your Devices to continue its projects here." Nothing is overwritten.
  - **This Mac's identity** comes from a new one-shot `sc-companion identity --state-dir D`
    (`{"ok":true,"device_id","device_name"}`, no network, never the key), the same `device_id`
    the link uses; the app asks once per launch. The helper now emits `devices` when browsing
    reports a state, so paired devices are known before any is found.
  - **macOS plumbing** (`app/src/objc.rs`, no new dependency): `NSUserActivity` is created,
    made current and invalidated on the main thread; the delegate's
    `application:continueUserActivity:restorationHandler:` is replaced at `Ready` with
    `method_setImplementation` (`class_addMethod` when absent), handling our type and calling the
    original for any other. Nothing activates the app; macOS does when the person accepts
    Handoff. No entitlement: Handoff between apps of one Team ID (K9LZ5QLRFQ) needs none.
- **Alternatives:** Serving only while Your Devices is open (the phone could not find the Mac,
  the owner's reason); asking before the first serve (sharing would not be on by default);
  a Rust Handoff crate (a new dependency); `webpageURL` / universal links (needs a domain and
  the internet); copying from an unpaired sender (the link refuses unpaired devices by design).
- **Consequences:** Every Mac with this build advertises `_simplecapture._tcp` while the app
  runs unless the person turns sharing off. Handoff works only between signed builds with the
  same Team ID, signed in to the same Apple Account with Bluetooth and Wi-Fi on; the dev host
  cannot show it. The iOS app implements the same contract. App Store review notes do not
  describe when the Local Network prompt appears (the D6.4 wording still waits on PR #17).

## ADR-082: A reliable device link between Apple devices

- **Status:** Accepted (2026-12-04, from a review of the device link). Apple devices only;
  Windows and Linux builds do not change. Replaces, for the serving side, docs/IOS_PLAN.md G.5
  "The phone runs one listener at a time and serves one connection; a second gets `error busy`".
  Protocol version stays 1. Provisional until ★ Gate D6.
- **Context:** The Mac's Your Devices sheet lists a device's projects and videos at the same
  moment, and the helper opened one connection per request, while `LinkServer` served one
  connection and refused the rest with `busy` ("another Mac is connected"). One of the two lists
  often failed, and the sheet called it "Another copy is running.", which is about this Mac, not
  the other device. Handoff from a phone opens the sheet just before it starts its copy: three
  connections racing. A copy paused by the phone going to the background resumed only after
  Bonjour reported the phone gone and back, which it often never does, so the copy sat "Paused"
  for ten minutes. The Mac could idle-sleep mid-copy. Pushes left half-done in `link-staging`
  stayed forever (only `.part` folders were swept). Opening a `.scpair` file paired without
  asking. A Handoff from a phone that is not sharing failed without saying what to do.
- **Evidence:** `swift test --package-path apple/SimpleCaptureKit` (new:
  `testSeveralConnectionsAtOnceAndOneTooManyIsBusy`, `testConnectTriesABusyDeviceAgain`,
  `testOneTransferPerProject`, `testListingsOfOneDeviceTakeTurnsAndACopyWaitsForThem`,
  `testTheMacStaysAwakeWhileACopyRuns`,
  `testSeveralConnectionsAtOnceKeepTheMacAwakeUntilTheLastCloses`; the old
  `testSecondConnectionIsBusy` became the first of these). `cargo test -p simple-capture-app`
  (new: `link::mac::paused::*` for the retry, `stale_link_staging_is_swept_and_fresh_staging_stays`,
  `import::tests::sweep_entries_deletes_what_nothing_changed_for_the_age`,
  `document::tests::an_opened_code_file_asks_with_the_name_of_who_showed_it`, the unreachable
  Handoff case in `handoff::tests`). `pnpm --dir ui test` (busy and listing texts, the pairing
  question). Device checks: docs/MANUAL_TEST.md LR1 to LR10.
- **Decision:**
  - **Server.** `LinkServer` serves up to `maxSessions` connections at once (default 4; a
    pairing listener still serves one); one more is answered `error busy` ("too many devices are
    connected"). It moves at most one transfer per item: a connection that `get`s a project's
    files (posters excepted), `get_export`s a video or `put_begin`s a push takes
    `project:<id>`, `export:<id>` or `push:<token>`, keeps it until `done`, `put_commit`,
    `put_cancel`, its next transfer or its end, and another device asking for the same item
    hears `error busy` ("another device is copying this now"). The same device (same
    `hello.device_id`) on a new connection takes the item over and its old connection is closed,
    since a device only reconnects when its old connection died. `connected` is reported when
    the first connection opens and `disconnected` when the last one closes, so the phone's
    "Connected to …" does not flicker; `identified` still comes per connection. A G.5 Mac sees no
    difference: it uses one connection.
  - **Client.** `LinkClient.connect` tries a `busy` answer again after 0.3 s, 1 s and 2 s
    (`Options.busyRetries`), then reports `busy`. The iPhone app gets this through the engine
    submodule.
  - **Helper.** `sc-companion` runs `list` and `exports` for one device one at a time, and a
    copy connects only once the listings already asked of that device are answered (later
    listings do not wait for the copy). While a pull, an export pull or a push runs, and while
    any device is connected to this Mac's server, it holds a `ProcessInfo` activity
    (`.userInitiated`, `.idleSystemSleepDisabled`) so the Mac does not idle-sleep; the display
    may still turn off.
  - **App.** A paused copy is tried again once it has been paused 3 s and its device is listed
    online, every 3 s after that; a `background` or `offline` failure of that try pauses it
    again, and ten minutes still count from when it first paused (progress past the bytes done
    at the try starts afresh). When sharing starts, `link-staging` entries and `.part` folders
    unchanged for 7 days are deleted. Opening a `.scpair` file shows "Pair with “<name>”?" /
    "Pair only with your own devices. A paired device can copy projects and videos to and from
    this Mac." with Cancel and Pair in the Library's confirm style; only Pair starts Enter a
    Code (the name comes from the code text, else the file's "Pair with <name>"). A Handoff copy
    that fails `offline` or `background` says "Open simple-capture on <device> and turn on Your
    Devices, then try again." `busy` reads "The <device> is busy with another copy. Try again in
    a moment.", and a failed listing uses the same texts as a failed copy. The Mac keeps the
    British "Export cancelled." (it says "colour" elsewhere); the iPhone app follows.
- **Alternatives:** One shared connection per device in the helper for every request (a long
  copy would block listing for minutes); keeping one connection on the server and only
  retrying (a copy holds the phone for minutes, so every listing meanwhile fails); retrying only
  in the helper (the iPhone app, which uses `LinkClient` to reach a Mac, would not benefit);
  `IOPMAssertionCreateWithName` (the same effect with more code); sweeping staging on every
  launch (sharing start is when staging is used, and it is on from launch by default anyway).
- **Consequences:** A phone or Mac with this build accepts four connections; an older phone
  still serves one, and the retries plus the helper's turn-taking make that work in practice.
  Two devices cannot copy the same project from one phone at the same moment; the second sees
  "busy" and can try again. A Mac with a device connected or a copy running does not idle-sleep;
  the activity ends with the copy or the last connection. Half-pushed items older than a week
  are lost (they could not be resumed by then anyway in practice).

## ADR-085: The phone as a remote for the Mac recorder, and recording markers

- **Status:** Accepted (2026-12-04, the owner approved Feature 1 of
  `build/specs/remote-and-capture.md` in the iOS repo, with the decisions below). Built in four
  pull requests: D1 markers in recording and one dispatch for hotkeys and the remote, D2 markers
  in the Mac editor, D3 the remote protocol in SCLink, D4 the bridge from the helper to the
  recorder. Protocol version stays 1; project `schema_version` stays 1. Apple devices only for
  the remote; markers work on every OS. Adds to docs/IOS_PLAN.md G.5 (new optional messages
  behind feature `remote`) and G.2 (optional `recording.markers`); IOS_PLAN.md itself is frozen
  and not edited. Provisional until the owner's device checks (docs/MANUAL_TEST.md RM1 to RM12).
- **Context:** Recording a walkthrough at a desk, the owner wants to start, pause and stop the
  Mac from the phone on the desk, read notes on the phone, and flag the good and bad moments so
  the edit is quick. The global shortcuts already start, pause, switch and show or hide the
  camera; a remote that calls different code would drift from them.
- **Evidence:** `cargo test -p simple-capture-core` (`markers_are_left_out_when_empty_and_round_trip`,
  the `mark` line in `journal_every_event.jsonl`); `cargo test -p simple-capture-record --test
  session_synthetic markers_survive_finalize_and_crash_recovery`; `cargo test -p
  simple-capture-app shortcuts` (`every_shortcut_runs_its_recorder_call`,
  `a_wrong_expected_phase_is_refused_without_a_call`, `a_failed_call_is_reported`). D2: `cargo
  test -p simple-capture-core edit::tests` (`markers_in_cut_out_ranges_are_dropped`,
  `a_marker_at_a_pause_sits_on_the_cut_once`, `speed_is_applied_and_copies_show_each_marker`),
  `editor::tests::editor_markers_follow_the_edited_timeline`, `pnpm --dir ui test` (the `;`
  and `'` jumps). D3: `swift
  test --package-path apple/SimpleCaptureKit` (`MessageTests` golden bytes for the six remote
  messages and the new codes, `RemoteTests` loopback). D4: `cargo test -p simple-capture-app`
  (`remote::tests`, among them `the_remote_and_the_hotkeys_make_the_same_recorder_calls`;
  `link::mac::remote_lines`), `RemoteBridgeTests` and
  `LoopbackCompanionTests.testTheHelperBinaryBridgesAPhoneRemoteToItsStdio` (the built
  `sc-companion` serving on 127.0.0.1, stdin scripted as the app, a `LinkClient` as the phone),
  `pnpm --dir ui test` (the switch and the chip).
- **Decision:**
  - **Markers in the project.** `recording.markers?: [{id, t_rec_ns, label?,
    source_device_id?}]`, ids `m1`, `m2`, … in the order placed, sorted by time, left out when
    empty; older builds keep the list through `Recording.extra`. Times are recording time
    (`host − start_host_ns`), like camera keys, so they follow every cut, move and speed change.
    A marker placed while paused sits at the start of that pause (the paused stretch is cut out,
    so that is where it lands in the edit). A blank label is no label. Markers can't be edited
    or deleted in v1 (owner decision).
  - **Crash safety.** Each marker is journaled when placed: `{"ev":"mark", host_ns, id,
    t_rec_ns, label?, source?}` (the spec's `Mark{host_ns,label,source}` plus the placed `id`
    and `t_rec_ns`, so recovery does not have to redo the pause rule). Recovery adds journaled
    markers the project does not have. An older build counts the line as unreadable and ignores
    it.
  - **Recorder API.** `Session::mark(label, source) -> Result<Marker>` (the spec said
    `Result<i64>`; the whole marker is returned so callers get its id and time) and
    `Session::markers() -> usize`; `Ctl::Mark` is a new control message. `Session::pause` and
    `resume` are untouched.
  - **One dispatch.** `app/src/shortcuts.rs` has `enum Action {Record, Pause, Switch(Option<
    SourceSpecDto>), Camera, Mark{label, source}, Open}` and `dispatch(controls, &action,
    expect) -> Result<Value, Refused>`; the hotkey thread and the remote both call it. `expect`
    names the phase the caller saw (`idle`, `countdown`, `recording`, `paused`, `stopping`,
    from `Core::recorder_phase`); a different phase is refused as `Refused::Changed` without
    calling anything, so a double tap can't toggle twice. `Controls` is a trait `Arc<Core>`
    implements, so tests check the calls with a fake.
  - **Mark hotkey.** "Add a marker", default ⌥⇧M (`Alt+Shift+KeyM`); `Core::mark` emits
    `recording-marked {id, t_rec_ns, label, markers}`. Outside a recording it does nothing but
    log "not recording".
  - **Markers in the Mac editor (D2).** `sc_core::edit::markers_on_timeline(edl, markers) ->
    Vec<TimelineMarker {id, tl_ns, label?}>`: a marker shows inside every screen clip that is not
    hidden and whose source range holds its time, both ends included (so one placed while paused
    sits on the cut the pause left), at `start_tl + (t_rec − src_in) / speed`; one in a cut-out
    range does not show, and one in a duplicated clip shows once per copy (the same id at the
    same time once). `editor_state` and every `editor-doc` update carry `markers` in that shape,
    so the UI never redoes the mapping. The ruler draws an orange flag per marker (its label as
    the tooltip and accessible name); `;` and `'` jump to the marker before and after the
    playhead, like ↑ and ↓ do for cuts. Also in D2: the recorder's Countdown option "None" reads
    "Off", as the iPhone app says.
  - **The remote protocol (D3).** Feature `remote` in `hello_ok.features`, served by the Mac
    (protocol version stays 1). `remote_state{id, since, wait_ms}` → `remote_state_ok{re, seq,
    state}`, answered at once when `seq > since`, else held until the state changes or
    `min(wait_ms, 20000)` ms pass (under the 30 s request and 45 s idle timeouts).
    `remote_action{id, action, expect?, label?, source?}` → `remote_action_ok{re, seq, state,
    pending}`. `remote_sources{id}` → `remote_sources_ok{re, sources: [{kind: "display", id,
    name, current}], pick_on_mac}`. `state = {phase, countdown_left?, elapsed_ns, source_name?,
    camera: {present, visible}, can: {record, pause, switch, camera, mark}, markers, error?}`;
    `phase` is idle, countdown, recording, paused, stopping or failed; `action` is record, stop,
    pause, resume, camera, mark or switch (`switch` without `source` opens the picker on the
    Mac). New `LinkErrorCode`s `forbidden` and `no_space` (Feature 2). `LinkServer(remote:)`
    takes a `RemoteControlProvider` (`isEnabled`, `allows(deviceID:)`, `state(since:waitMs:)`,
    `action(_:from:)`, `sources`): `remote` is listed only while it is enabled; with none the
    requests are `unknown_type` as on an older Mac; while off, or for a device the provider does
    not allow, `forbidden`. The PeerStore check sits behind `allows` (the spec put it in
    `ServerSession`, which has no PeerStore). The phone long-polls on one connection and sends
    actions on another, since a connection carries one request at a time. `LinkFeature.clock`
    and the ping times are left to Feature 2 (D6), which uses them.
  - **The bridge (D4).** In the helper, `CompanionRemote` keeps the latest `(seq, state)` the
    app pushed (`remote_state{seq, state}`; an older `seq` is ignored), wakes long polls, and
    is enabled by `remote_enable{on}`. A phone's action or sources request becomes the event
    `remote{id, action, device?, device_name?, expect?, label?, source?}` (`action: "sources"`
    for `remote_sources`) and waits up to 5 s for `remote_done{id, ok, pending?, code?,
    message?, sources?, pick_on_mac?}`; no answer is `internal` "the Mac app did not answer".
    `remote_peer{connected}` reports a phone that long-polls (gone 3 s after its last poll
    ends). In the app, `remote::answer` checks the phase (`record` needs idle; `stop`
    countdown, recording or paused, so Stop during the countdown cancels it; `pause` recording;
    `resume` paused; the rest recording or paused; a missing `expect` means the phase now, and
    any mismatch is `changed` "the recorder is <phase> now"), refuses Record without a saved
    source as `not_ready` "Choose what to record on the Mac first", then runs
    `shortcuts::dispatch` on its own thread and waits 1.5 s: still running (a countdown, a
    save) answers `pending: true`. The new state is pushed before `remote_done`, so the reply
    carries it. `Core::emit` notes `recording-state`, `recording-paused`, `countdown`,
    `settings-changed` and `recording-marked` and pokes a thread that works out
    `Core::remote_snapshot` and sends it with the next `seq` (kept across helper restarts).
    `source_name` is the display's name, "Part of <display>", "A window", "An app", "The picked
    source" or "Camera"; a failed start shows `phase: "failed"` with its error until the next
    start. "Let paired devices control recording" in Your Devices (`link_remote{on}`,
    `remote_control` in `link-prefs.json`, which now keeps every choice when one changes) is on
    by default and shown with the sharing switches; the bar shows a "Remote" chip while a phone
    follows it.
  - **Owner decisions taken** (spec, "Decisions taken"): (1) remote control is on by default for
    paired devices, with a "Let paired devices control recording" toggle in Your Devices;
    (2) the remote is allowed for a device whose id is in the helper's PeerStore. This is best
    effort: every paired device shares this Mac's link key, so a forgotten device still holds
    it; changing the key on Forget is not done now; (3) Switch Source on the phone offers the
    displays plus "Pick on Mac"; (4) a phone that is not ready at Record refuses the start with
    a "Record without <iPhone>" choice (Feature 2, ADR-086); (5) the phone's capture waiting
    screen works in the foreground, Mic mode continues in the background once recording,
    Camera mode needs the app in front (ADR-086); (6) `mac_lost` auto-stop after 10 minutes,
    merged captures deleted 7 days after `done` (ADR-086); (7) Remote and Capture may run on
    one phone at once, on separate connections.
- **Alternatives:** Markers as text items or chapter cuts (they would export or change the
  edit); markers in editor time (a later cut would move them off their moment); a separate
  remote code path calling `Core` directly (it would drift from the hotkeys); journaling only
  the host time (recovery would need the pause rule again).
- **Consequences:** Every recording made with a marker has `recording.markers`; older builds
  keep and ignore it. The Mark hotkey takes ⌥⇧M by default; a clash shows the existing
  "Another app is using it" note in Shortcuts.

## ADR-084: One landing rule for the Mac and the phone

- **Status:** Accepted (2026-12-04). Replaces the duplicate rule of docs/IOS_PLAN.md G.5 "Landing
  on the Mac" step 5 for the Mac, and the phone's own `sc-mobile` `library::land` (phone ADR-059)
  once the phone moves its engine pin. The project format is unchanged.
- **Context:** The Mac (`app/src/import.rs::land`) and the phone (`rust/sc-mobile/src/library.rs`)
  landed copied projects with two functions that had drifted. The phone never wrote
  `imported_from`, recognised "the same project" by comparing `project.json` bytes and file
  sizes, and kept the sender's folder name. The Mac recognised it by `imported_from.rev` only. So
  a project that went phone → Mac → phone unchanged came back as a duplicate (the Mac had added
  `imported_from`, so `project.json` differed), and one that went Mac → phone → Mac unchanged
  did too (the Mac's own project has no `imported_from.rev` to match).
- **Evidence:** `cargo test --locked -p simple-capture-core landing::` (a new project lands under
  the `create_project_dir` name by a rename and gets `imported_from`; a missing track is refused
  and the staged folder stays; same `id` and `rev` is already here, the staged folder left for
  the caller; same `id` with another `rev` and other content gets a fresh `id`; same `id` and
  same content with no `rev` is already here; a project that went to another device and came back
  with `imported_from` added is already here, both ways; one edited on the other device comes back
  as a copy; a taken folder name gets the next number; `rev` follows the G.5 lines);
  `cargo test --locked -p simple-capture-app import::`; `scripts/ci/ios-check.sh`.
- **Decision:**
  - `sc_core::landing::land(staged: &Path, root: &Path, from: &Origin) -> Result<Landed, String>`
    is the one rule; `Origin{device_id: Option<String>, rev: String}`,
    `Landed{dir, already, id, fresh_id}`. `project_files`, `rev`, `INCOMING` and `MANIFEST` move
    with it. The Mac's `import::land` calls it and still answers "Already on this Mac" as an error,
    so its callers are unchanged.
  - **Already here**, nothing added, the staged folder left for the caller to delete: a Library
    project with that `id` or `imported_from.project_id` imported at the same `rev` (the Mac's
    rule, unchanged), or one with that `id` whose files are byte for byte the same and whose
    `project.json` is equal once `imported_from` is set aside on both (new). Anything else with
    that `id` or `imported_from.project_id` gives the copy a fresh `id`.
  - Everything else is the Mac's behaviour as it was: `imported_from{device_id, project_id, rev}`
    is written on every landing (`project_id` is the `id` it arrived with), `.manifest.json` is
    deleted, and the folder is renamed into the Library under the `create_project_dir` name from
    `created_at` and the title, `" 2"`, `" 3"`, … when taken. On an error the staged folder stays.
  - Changed on the Mac: a project whose `id` is already in the Library with the same content and
    no `rev` match is now "Already on this Mac" instead of a fresh copy (the old test
    `a_library_project_with_the_same_id_and_no_rev_gets_a_copy` becomes two: other content →
    copy, same content → already). `on_mac` in a device's listing still compares `rev` only, so
    such a project shows as not on this Mac until it is copied, then lands as already here.
- **Alternatives:** Comparing `project.json` bytes (the phone's rule; fails once either side adds
  `imported_from`); comparing a `rev` computed without `imported_from` (needs a canonical
  `project.json` serialisation both apps agree on, and hashes every file of the Library copy
  anyway); recording every `rev` a project was sent at (a format change); keeping two functions.
- **Consequences:** The content check reads the Library copy's files only when a project with
  the same `id` is there and no `rev` matched; files are compared by size first. The phone gets
  the Mac's folder names and starts writing `imported_from` when it calls this function; it needs
  a `rev` (`landing::rev` of the staged folder when the sender gave none).

## ADR-086: A phone as a synced microphone and camera for a Mac recording

- **Status:** Accepted (2026-12-04; the owner approved the feature and the decisions below, from
  the remote-and-capture spec). Built in parts: D5 (clock fit, capture manifest, merge: this
  entry), D6 (capture protocol in SCLink), D7 (recorder hooks), D8 (orchestration on macOS), D9
  (UI), and the iPhone side (iOS ADR-069). Project schema_version stays 1 and protocol version
  stays 1; every new field is optional. Provisional until the Feature 2 device gate.
- **Context:** The recorder records one camera and one microphone (`RecordRequest.camera`,
  `RecordRequest.mic`). People want the phone's better camera or a microphone close to them.
  Recording time on the Mac is `host − start_host_ns` with pauses left in the files as gaps and
  cut out by the EDL (`edl_between_pauses`); the phone's own recordings (G.3) remove pauses from
  the file instead. Audio is placed by sample count (the reader ignores in-file timestamps), so a
  clock drift between two devices (two crystals ±20 ppm apart drift up to about 140 ms an hour)
  has to be corrected while the file is written; afterwards it would need re-encoding.
- **Evidence:** `cargo test -p simple-capture-core` (`clocksync::tests::*`: offset ±5 s, skew
  ±50 ppm, exponential jitter with mean 3 ms, 10% slow pings and slow bursts of +80 ms, within
  1 ms at the midpoint and 2 ppm over 10 minutes; one burst; the skew rules;
  `remote_capture::tests::*`: the golden `crates/core/tests/fixtures/capture_v1.json`, a start
  mismatch refused, a failed move put back, roles, drift warning).
  `cargo test -p simple-capture-player --test remote_capture`: a synthetic Mac recording with two
  pauses and a phone capture made from a synthetic camera-only recording's files, with a known
  live mapping and a 40 ppm clock fit; the merged `camera` is the main camera, the microphone
  lands within 1 ms of the expected `first_sample_offset_ns`, the timeline shows the expected
  phone frame after each pause, and the phone's sound is muted or not by role.
  D6: `swift test --package-path apple/SimpleCaptureKit` (`MessageTests` golden bytes for every
  `cap_*` message and timed `ping`/`pong`, `HostClockTests` against `CMClockGetHostTimeClock`
  within 1 µs, `CaptureTests` loopback: `syncPing` against a server 5 s ahead, the untimed G.5
  pong, arm to pull and `done`, mic only, busy and same-device takeover, `no_space`, bad and
  unknown sessions, `setTXT`; `FixtureBinaryTests` with `--capture`). D8: `cargo test -p
  simple-capture-app capture` (fake helper: samples refit into `cap_sync`, a refused arm refuses
  the start, the recorder's instants reach the phone and `.sync/<device>.jsonl`, a reconnect
  replays the log, `cap_stopped` → copy → merge, an open editor waits for Reload, a failed copy
  is tried again, the launch scan; with the release helper built, `link::loopback::
  a_phone_records_for_a_recording_and_lands_in_it` runs `sc-companion` against
  `sc-link-fixture --capture` and lands and merges into a temporary Library), `swift test`
  (`CaptureLinkTests`: the helper's link against a canned phone, queued commands delivered once
  it comes back, `cap_failed`).
  D9: `pnpm --dir ui test` (`tests/capture.test.ts`: the menus' phones, the status line, the
  chip's colours and reasons, the Saved and editor texts), `pnpm --dir ui check`; device checks
  docs/MANUAL_TEST.md DC1 to DC11.
- **Decision:**
  - **Direction.** The Mac is the client of the phone's `LinkServer`; the phone serves while it
    waits ("Record for this Mac"). Pull, `busy` retry and paused copies are reused.
  - **Roles.** The phone is offered *as* the camera and/or the microphone in the existing menus
    and replaces the Mac's device there. Its camera becomes the recording's own camera track
    (id `camera`, overlay `cam0`, linked to the screen and following every edit), not an
    ADR-080 take. Its microphone becomes an extra `mic-N` track; when the phone is only the
    camera, its sound is still recorded and kept muted in `audio_mix` as a backup.
  - **Time.** The phone stamps samples in Mac recording time through a live mapping `L` from its
    host clock to the Mac's, updated by the Mac's clock fits and slewed (never stepped), so file
    time is recording time and older builds play the files. Pauses use the Mac's meaning:
    paused samples are dropped but not subtracted, so the Mac's EDL cuts them exactly.
  - **Clock fit (`sc_core::clocksync`).** Pings `t1..t4`, grouped into bursts (a gap over 1 s
    starts a new one); the least-delayed ping of each burst (delay over 200 ms or negative is
    discarded); weighted least squares of `P = M + a + s·(M − M̄)` with
    `w = 1/(δ/2 + 0.5 ms)²`; one robust refit dropping bursts beyond `max(3σ, 2 ms)`
    (σ = 1.4826·median|r|) and keeping at least 2; skew only from 3 bursts over 60 s, and a skew
    over 200 ppm is refused (taken as 0). `fit(&[SyncSample]) -> Option<ClockFit>`, with
    `phone_of_mac` and `mac_of_phone` (`M = M̄ + (P − M̄ − a)/(1 + s)`).
  - **Capture folder.** `tracks/…` and `capture.json`, sent last;
    `sc_core::remote_capture::CaptureManifest` is the contract and the iPhone app mirrors it with
    the golden fixture. `recording.remote_captures[]` lists each phone (roles, lens, state
    `pending|merged|failed|discarded`, merged track ids, `ended`, and the fit used) and is
    written when the recording starts, so it survives a crash of the Mac.
  - **Merge (`merge_capture`).** Refuses a capture whose `start_mac_ns` is not the recording's
    `start_host_ns`, a session the recording does not list, another device's capture or one
    already merged; moves the files into `tracks/` and puts them back when anything fails.
    Each track's `first_sample_offset_ns` is the platform reader's origin for that file plus a
    correction `e(mid)`, where `e(h) = F⁻¹(h) − L(h)` with `F` the final fit from the Mac's
    persisted samples; the spread of `e` over the track's start and end is reported when over
    20 ms. Without a fit (the Mac's samples are gone) the correction is 0. The reader origin is
    a callback because `sc_core` has no decoder.
  - **Recorder hooks (D7).** `RecordRequest.remote` is written to `recording.remote_captures`
    in the first project.json; `RecordRequest.keys_without_camera` records placement keys from
    `camera_key` on although the recording has no camera, and the final layout (and recovery)
    points overlay `cam0` at track `camera` when a remote capture is the camera.
    `Session::pause` and `Session::resume` return the host instant they stamped (a repeated
    pause returns the open pause's start, a repeated resume the last pause's end), so the same
    instants reach the phone; `Session::start_host_ns()` gives recording time 0.
    `RecorderSettings.{phone_camera, phone_mic}` hold the chosen phone's link device id.
  - **Owner decisions taken (spec "Decisions taken", 4 to 6).** (4) A phone that is not ready
    when Record is pressed refuses the start with that message and a "Record without <iPhone>"
    button. (5) The phone's waiting screen works in the foreground; once recording starts, Mic
    mode continues in the background (audio mode), and Camera mode needs the app in front
    (iOS stops the camera when it leaves). (6) With no contact from the Mac for 10 minutes the
    phone stops the capture (`mac_lost`); merged captures are deleted from the phone 7 days
    after the Mac's `done`.
  - **Protocol (D6, feature `capture` and `clock`).** Sixteen optional messages; a server lists
    `capture` and `clock` when it has a `CaptureProvider` (the phone's `MacCaptureSession`; the
    Mac's own server never does). `ping{id, t1?}` → `pong{re, t1?, t2?, t3?}`: any server of
    this build echoes `t1` and stamps `t2` right after the frame arrives and `t3` right before it
    answers, in `HostClock` ns (`clock_gettime_nsec_np(CLOCK_UPTIME_RAW)`, the clock of
    `CMClockGetHostTimeClock` and the recorder's `mach::now_ns`); a ping without `t1` gets the
    G.5 pong byte for byte. `cap_hello{}` → `cap_hello_ok{mic, camera:"front"|"back"|null,
    state, session?, free_bytes}`; `cap_arm{session, mic, camera, title?, mac_project_id?}` →
    `cap_arm_ok{tracks:[{kind, codec, sample_rate?, width?, height?, fps?}]}`; `cap_sync{session,
    anchor_mac_ns, offset_ns, skew_ppm, rtt_ns}`, `cap_start{session, start_mac_ns}`,
    `cap_pause`/`cap_resume{session, at_mac_ns}` and `cap_cancel{session}` → `cap_ok{state}`;
    `cap_stop{session, at_mac_ns}` → `cap_stop_ok{project:"cap-<session>", total_bytes, ended}`
    once the files are complete; `cap_status{}` → `cap_status_ok{state, session?, elapsed_ns,
    free_bytes, warning?, ended?}`; `cap_list{}` → `cap_list_ok{captures:[{session, project,
    mac_project_id?, state, bytes, merged}]}`. `state` is `idle|waiting|connected|armed|
    recording|paused|finishing|finished|failed`. Two additions to the spec's table:
    `cap_arm.mac_project_id?` (the only way `cap_list` can report one) and `camera` as an
    explicit `null` for no camera. A session id is 8 to 64 lowercase hex digits (the Mac uses
    16), anything else is `bad_request`, so it is safe as the phone's folder name. A request
    naming a session takes `capture:<session>` for its connection the way a transfer takes its
    item (ADR-082): the same Mac on a new connection closes its dead one, another device hears
    `busy`. Replays change nothing: a pause or resume at an instant the phone already has, a
    start at the same time, an arm of the session it is armed with, and a stop or cancel of a
    finished capture answer as the first time. The finished folder is pulled with `manifest`,
    `get` and `done` as project `cap-<session>`, never listed; `done` means the Mac has the
    files. The Bonjour TXT `cap=m|c|mc` comes from `LinkServer.setTXT` (`v`, `id` and `pair`
    stay the server's) and reaches the Mac as `LinkBrowser.Service.capture` and the helper's
    `devices[].capture`. `sc-link-fixture --capture TEMPLATE [--capture-roles m|c|mc]` is a
    canned phone (`DirectoryCaptureProvider`) for the tests.
  - **Orchestration on the Mac (D8, macOS only).** The helper keeps one connection per phone
    (`cap_open{device}` to `cap_close`): it takes the app's `cap_arm`, `cap_sync`, `cap_start`,
    `cap_pause`, `cap_resume`, `cap_stop` and `cap_cancel` lines in order (queued while the
    phone is away), polls `cap_hello` (no session) or `cap_status` (a session) every 2 s, runs a
    burst of 8 timed pings 20 ms apart when armed, every 15 s while recording and before the
    stop, and connects again every 3 s while open. It reports `cap_state{device, connected,
    ready?, state?, session?, mic?, camera?, free_bytes?, elapsed_ns?, warning?, ended?}` on a
    change, `cap_samples{device, session, samples}`, `cap_stopped{device, session, project,
    total_bytes, ended}`, `cap_failed{device, op, session?, code, message}` and, for a one-off
    `cap_list{device}`, `cap_list{device, captures, error?}`. The app (`link.rs`, a `Capture`
    per phone and recording) refits on every burst with `clocksync::fit` and sends the fit as
    `cap_sync`; logs every command and burst to `<project>/.sync/<device>.jsonl` (not sent by
    the link, a dot folder); replays its whole log, with the latest fit after the arm, when the
    phone comes back after being away; and on `cap_stopped` copies `cap-<session>` into
    `<project>/.sync/cap-<session>.part` through the one transfer slot (waiting its turn, tried
    again every 3 s for 10 minutes while the phone may come back), then merges it with the fit
    from all bursts and the platform's audio reader as the origin, and deletes the copy. While
    the editor has the project open the merge waits for its Reload (`link_capture_reload`:
    save, merge, reopen). Record with a phone chosen (`RecorderSettings.phone_camera`,
    `phone_mic`) waits up to 3 s for it to be reachable and waiting with the role asked;
    otherwise the start is refused with "Open simple-capture on <iPhone> and choose Camera for
    Mac." (or Mic, or Camera and Mic) and a `capture-refused` event. The phone is armed before
    the countdown (session `capture_session_id`, 16 hex digits); after the countdown every
    phone must have answered within 5 s (a refusal is the start's error). The recording lists
    each phone in `recording.remote_captures` with `keys_without_camera` for a phone camera; a
    phone microphone or camera replaces the Mac's. Its start (`start_host_ns`), the instants
    `Session::pause` and `resume` return, the host time just before `Session::stop` and a
    discard (`cap_cancel`) reach the phone. With a phone still to land, the editor opens after
    the Saved window has waited up to 20 s for it (or until the phone is away). At launch,
    Library projects changed in the last 7 days with a `pending` capture are listed; once their
    phone is online the Mac asks `cap_list` and copies a finished capture, or stops one still
    recording at the recording's `stop_host_ns`. The app tells the UI through `capture-changed`
    (`{captures, phones, devices}`), `capture-refused`, `capture-ready` and `capture-merged`;
    `link_captures` returns the same snapshot and opens a link to each chosen phone.
  - **UI (D9).** In "Screen + Camera" the Camera menu lists "<iPhone> (simple-capture)" for each
    paired phone online whose TXT `cap` offers the camera, and the Microphone menu does the same
    for the microphone (and keeps a chosen phone listed while it is away). Choosing one stores
    `phone_camera` or `phone_mic` and clears `camera` or `mic`; "Screen + Camera" stays
    available with only a phone camera. A status line under the menu reads "Ready · front
    camera" (or "Ready") from the phone's last `cap_state`, otherwise "Open simple-capture on
    <iPhone> and choose Camera for Mac" (or Mic). A refused start shows its sentence with
    "Record without <iPhone>", which records this once without the phone (no camera; the Mac's
    default microphone in place of a phone microphone) and leaves the choice for the next
    recording. The bar shows a chip per phone: green while it records, amber while it can't be
    reached (it keeps recording), red once it stopped on its own (with the reason: a call, the
    phone locked, out of space, lost this Mac). The Saved window says "Adding <iPhone>'s
    recording…" while it is on its way; the editor's status bar says the same, then
    "<iPhone>'s recording is ready — Reload" when the copy waits for the editor, or why it could
    not be added. The Panel asks `link_captures`, which starts the helper only when a phone is
    chosen (with "Keep sharing" on, the default, it already runs). Not done: the Preview
    window's placeholder box for a phone camera (spec §1 "Preview"); placement keys still
    record (D7 `keys_without_camera`), but there is no box to drag until the phone's camera is
    merged. (Done since in ADR-088: the bubble and a live low-rate picture.)
- **Alternatives:** The phone's camera as an ADR-080 take (unlinked: later cuts to the screen
  would not follow, one clip per piece between pauses, its microphone plays only under its own
  clips); correcting drift after the recording (audio is placed by sample count, so it would mean
  re-encoding); removing pauses from the phone's files as G.3 does (a late pause or resume
  command would then shift everything after it); audio cross-correlation (LAN sync with min-RTT
  filtering is within about 1 to 3 ms; kept as a later check when the delay is over 20 ms, using
  the muted backup microphone); the Mac serving and the phone connecting (the phone already
  serves, and its retry and pause code is in place).
- **Consequences:** A recording can have a picture-in-picture camera and a microphone from a
  phone, with lip sync within a few milliseconds on a LAN. A late pause leaks media that is never
  played; a late resume or start loses up to the one-way delay at that edge. There is no live
  phone picture on the Mac while recording: the preview shows a placeholder and placement keys
  still record (D7 `keys_without_camera`). Until the merge, the player shows no camera. (ADR-088 adds the bubble, a
  low-rate picture and the editor's stand-in.)

## ADR-087: One look with the phone app

- **Status:** Accepted (2026-12-04, the owner's request to align the two apps' design wherever
  desktop and touch need not differ). The iPhone and iPad half is iOS ADR-072 (iOS commit
  e0686df); this is the Mac half it lists under Consequences.
- **Context:** The owner asked that a colour scheme, layout, font, control or icon design, or
  menu and settings order used in one app be used in the other where sensible. The iOS app
  took the Mac's green accent, take colours and numbering, waveform, marker colour, icons and
  labels (iOS ADR-072). An audit of the Mac app against the phone's found five differences in
  the other direction: the inspector tabs were Clip, Text, Camera, Audio, Frame where the
  phone's tools go Clip, Text, Blur, Camera, Frame, Audio; a Damaged project's badge was grey
  (the phone's is red); the editor toolbar drew Text and Blur as a typed "T" and "▦" (the phone
  uses SF Symbols `textformat` and `mosaic`) and Your Devices used the phone icon (the phone
  uses `laptopcomputer.and.iphone`); the phone's keyboard commands are menus (Playback and
  Timeline, iOS `EditorCommands`) while the Mac's keys were only in tooltips; and the Mac's
  timeline lanes were Screen, Camera, Text, Blur where the phone's are Text, Blur, Screen,
  Camera.
- **Evidence:** `cargo test -p simple-capture-app appmenu` (the Playback and Timeline items
  in the phone's order, and equal to `ui/tests/editor_menu.json`) and `objc` (the display-only
  menus carry their keys only while open; other menus keep theirs). `pnpm --dir ui test`
  (`editorkeys.test.ts`: for every menu item, the key it shows and the menu event run the same
  editor action; the editor's other keys unchanged). A Swift check on the main thread
  (`NSMenu.performKeyEquivalent`) showed a menu item takes its plain key even when its menu's
  delegate answers NO to `menuHasKeyEquivalent:forEvent:target:action:`, and does not once the
  item has no key equivalent. `pnpm --dir ui check`. MANUAL_TEST §10k UX1 to UX10.
- **Decision:**
  - Inspector tabs: Clip, Text, Camera, Frame, Audio (the phone's order without its Blur,
    Silences and Captions tools, which on the Mac are the toolbar's Blur, Remove Silences… and
    Captions… buttons).
  - Library badges: Damaged is red like Recording; Recovered stays orange and Can't Open grey.
  - Icons (`Icon.svelte`, 16-unit line icons, stroke 1.35): `text` (a large and a small A, like
    `textformat`), `blur` (a grid of squares, like `mosaic`) and `devices` (a laptop and a phone,
    like `laptopcomputer.and.iphone`). The toolbar's Text and Blur use them; Your Devices (the
    Library button, the sheet's title and empty state, and the recorder's sharing note) uses
    `devices`; a single phone (bar chip, Panel menus) keeps `phone`.
  - Menu bar: Playback and Timeline menus between Edit and Window with the phone's names, order,
    separators and keys (iOS `EditorKey`): Playback — Play or Pause (Space), Play Backward (J),
    Stop (K), Play Forward (L), Back One Frame (←), Forward One Frame (→), Back One Second (⇧←),
    Forward One Second (⇧→), Previous Cut (↑), Next Cut (↓), Previous Marker (;), Next Marker
    ('), Go to Start (Home), Go to End (End); Timeline — Split at Playhead (S), Delete (⌫), Mark
    In (I), Mark Out (O), Clear Selection (Esc), Add Text (T), Add Blur Box (B), Zoom In (⌘=),
    Zoom Out (⌘-), Snapping (N), Export… (⌘E). They are enabled only while the editor window is
    focused. A click sends `editor-command` `{command}` to the editor, which runs the same
    function as the key (`ui/src/lib/editorkeys.ts` maps keys and menu events to one command
    table in `Editor.svelte`).
  - The keys stay with the editor: the two menus only show them. AppKit performs a menu item's
    key equivalent before the web view sees the key, so a plain S, Space or ← as a real
    accelerator would split or play while someone types in a text field. The items carry their
    keys only while their menu is open (`menuWillOpen:` puts them on, `menuDidClose:` takes
    them off; `objc::menus_keys_display_only`), so a key press always reaches the editor's own
    handler, which ignores editor keys while an input, textarea, select or editable element has
    focus (`typing()`), as before. ⌘E also stays in File (macOS's place for Export…), where it is
    a real accelerator as before.
  - Timeline lanes, top to bottom: Text, Blur (when there is one), Screen, Camera. The chain
    button stays between Screen and Camera; hit testing is per lane element, so no index
    changes.
  - Kept different on purpose: the sidebar inspector (the phone uses tool sheets and an iPad
    column), hover tooltips, native macOS controls, fixed 13 px text (the phone uses Dynamic
    Type), the floating recorder (the phone's Record screen is full screen), Move to Trash (the
    phone deletes into Recently Deleted), Export… in File as well as Timeline, and Edit's
    standard Undo, Redo, Cut, Copy, Paste and Select All (the phone's Duplicate stays ⌘D in the
    editor, as before).
- **Alternatives:** Real accelerators routed through the menu and back to the editor (a key
  typed into a text field would be taken by the menu before the field sees it, and there is no
  way to give it back); menus without keys shown (the phone's menus show them, and the Mac's
  were hidden in tooltips); a delegate answering NO to `menuHasKeyEquivalent:…` (AppKit performs
  the key anyway, checked above); disabling the menus while a field has focus (a race with the
  key press, and the items would grey out while typing).
- **Consequences:** The two apps list the same editor tools in the same order with the same
  names, keys and icons. The Playback and Timeline items show their keys only when opened from
  the menu bar; while a menu is open its items have their keys, as in any menu. If the editor
  ever wants a key that is not a menu item, it adds it to `editorkeys.ts` and, to show it, to
  both menus' tables (`appmenu.rs` and `ui/tests/editor_menu.json`, which the tests keep equal).

## ADR-088: A live picture of the phone's camera in the Mac's preview bubble

- **Status:** Accepted (2026-12-04, owner request: "Can you make the Mac's preview show a box for
  the phone's camera like it would a regular camera"). Completes what ADR-086 left out ("the
  Preview window's placeholder box for a phone camera"). Protocol version stays 1; the new
  request is optional and behind a feature. Provisional until the Feature 2 device gate.
- **Context:** With a phone chosen as the camera (ADR-086) the Mac records no camera of its own,
  so the Preview window had no bubble: placement keys still recorded (D7
  `keys_without_camera`), but there was nothing to see, drag or resize until the phone's file was
  merged after Stop. A phone used as an ordinary camera source (Continuity) always had a bubble.
- **Evidence:** `swift test --package-path apple/SimpleCaptureKit` (`MessageTests` golden bytes
  for `cap_preview` and `cap_preview_ok`; `CaptureTests`: frames with a growing `seq` on a second
  connection beside an armed and recording capture, `not_ready` without a camera or outside the
  mode, a provider without the preview is not listed, answers `unknown_type` and its default is
  `not_ready`, the client never sends `cap_preview` to a phone without `capture_preview`;
  `CaptureLinkTests`: frames reach the app as `cap_preview` events and stop when the app says
  off, an older phone is never asked and gives `cap_preview_none unsupported`, a lost phone gives
  `offline`). `cargo test -p simple-capture-app` (`phone_cam::tests::*`: the placeholder, decoding
  and flipping a mirrored picture, live/stale/lost; `stage::phone_tests::*`: the bubble for a
  phone camera has a Mac camera's rectangle and is filled by the placeholder or the picture;
  `link::mac::capture_lines::the_preview_asks_for_pictures_only_while_shown`,
  `pictures_reach_the_preview_and_a_lost_phone_shows_the_placeholder`; with the release helper
  built, `link::loopback::a_phone_records_for_a_recording_and_lands_in_it` also gets two pictures
  from `sc-link-fixture --capture` through `sc-companion`). `cargo test -p
  simple-capture-player --test remote_capture` (`a_stand_in_shows_the_phone_camera_until_the_merge
  _and_follows_its_keys`). `pnpm --dir ui test` (`tests/capture.test.ts`: the bubble rule and its
  words). Device checks: docs/MANUAL_TEST.md DC12 to DC15.
- **Decision:**
  - **Protocol (feature `capture_preview`).** `cap_preview{id, since_seq?}` →
    `cap_preview_ok{re, seq, jpeg, width, height, mirrored?}`, or `error not_ready` while the
    phone has no picture (not in "Record for this Mac", the camera not offered or not started).
    `jpeg` is the JPEG's bytes in standard base64 inside the JSON (Swift's `JSONEncoder` writes
    `Data` that way), not a data frame: a frame is at most 256 KiB (`CapturePreviewLimits.
    maxJPEGBytes`, about 340 KiB of base64, far under the 1 MiB JSON frame limit), so one JSON
    reply keeps the client's one-request-one-reply matching by `re` with no stream state, and the
    helper hands the same base64 string to the app on stdout without re-encoding. `get`'s
    `get_ok` + data frames + `get_end` exist for files of any size; a preview frame is not one.
    `seq` grows with every new picture; `since_seq` is the one the Mac has, and a phone without a
    newer picture may wait up to 500 ms before answering with what it has. A server lists
    `capture_preview` in `hello_ok.features` only when its `CaptureProvider.offersPreview` is
    true, and the Mac's `LinkClient.capPreview` throws `unknown_type` without sending to a phone
    that does not list it, so older phones are never asked. `CaptureProvider` gains `var
    offersPreview: Bool` (default `false`) and `func preview(sinceSeq:from:) async throws ->
    CapturePreviewFrame` (default: throws `CaptureError(.notReady, …)`), so the iPhone app
    compiles unchanged until it implements them. A request that names no session takes no
    `capture:` key, so it runs on its own connection beside the capture.
  - **What the phone sends.** At most 320 px on the long side, upright as the recorded file
    plays, JPEG quality around 0.6, about 4 a second (the Mac asks every 250 ms and never faster;
    a phone may answer the same picture again or wait for the next). `mirrored: true` when the
    picture is the front camera's selfie view (flipped compared with the file); the Mac flips it
    back and applies its own mirror setting, as for its cameras. The phone keeps serving pictures
    while it records, below the recording in priority.
  - **On the Mac.** The helper runs one `CapturePreview` per phone (`cap_preview{device, on}`) on
    a connection of its own, apart from the capture link, so a picture never delays an arm,
    start, pause or stop. It emits `cap_preview{device, seq, jpeg, width, height, mirrored}` for
    each new picture and `cap_preview_none{device, reason}` (`not_ready`, `unsupported`,
    `offline`) once per change; after `not_ready` it asks again in 1 s, an older phone again in
    30 s (in case its app was updated), a lost one at the capture link's reconnect pace. The app
    asks for pictures only while the Preview window shows a phone camera's bubble (shown, a phone
    chosen as the camera, the camera not the main source) and says off when it hides, keeps the
    newest picture per phone in memory, and draws it through the same camera layer as a Mac
    camera (`stage::camera_layer`), so the bubble's shape, size, corners, border, shadow, handles,
    drag, resize, wheel zoom and recorded keys (`camera_key_live`, overlay `cam0` → track
    `camera`) are those of a regular camera before and during the recording. A picture older than
    2 s, a `cap_preview_none` or a lost phone brings back the placeholder: a square neutral fill
    (#3a3a3c) with a phone glyph, cropped by the bubble's shape, and over it the words
    "<iPhone> camera" (and "No picture", with the glyph struck through, while the phone is lost),
    never an empty hole. The page learns which from `stage-phone{name, picture, lost}`.
  - **Editor before the merge.** While a recording's phone camera is `pending` and its track is
    not in the project (D9's Reload path), the editor's timeline draws a stand-in in its place:
    the phone's last picture, else the placeholder, placed by `cam0`'s keys
    (`TimelineVideo::set_camera_stand_in`), so the bubble shows and can be dragged
    (`set_camera_key`). Exports never draw it; once merged, the phone's own frames win.
  - **Why it is not a quality stream.** The recording is still the phone's own file, copied and
    merged after Stop (ADR-086); the picture only lets the person see and place the bubble. A
    320 px JPEG (10 to 25 KB) at 4 fps is about 50 to 130 KB/s with base64 on the local
    network, cheap for the phone while it records 1080p, and needs no codec, jitter buffer or
    clock alignment.
  - **Privacy.** Pictures travel only over the paired, encrypted device link on the local
    network, are kept in memory for the bubble and the editor's stand-in, and are never written to
    disk, logged or sent to a page as an event (the page gets only `stage-phone`'s three fields;
    the native renderer draws the picture).
- **Alternatives:** A data frame after `cap_preview_ok` (as `get` streams files): needs a second
  read per request and a stream state in the client and helper for no gain at this size. A video
  stream (HEVC over the link): far more code on both sides and battery on the phone, for a
  picture that only places a bubble. Drawing the picture in the page (`<img>` in the bubble's
  box): the border, shadow and mirror would be a second copy of the compositor's, and the native
  Preview draws under the page. A placeholder only: the owner asked for it to look like a camera.
- **Consequences:** With a phone chosen as the camera the Preview window shows a bubble that
  looks and moves like a regular camera's, with a live low-rate picture once the iPhone app
  implements `cap_preview` (until then, and for older phones, the placeholder). The picture lags
  the phone by up to about 250 ms plus the link's delay. The editor shows the bubble between Stop
  and the merge. (Since ADR-089: the editor's stand-in carries the same words as the Preview
  window's placeholder, and a recording started with "Record without <iPhone>" no longer shows
  the phone's bubble.)

## ADR-089: The Preview window shows the recording's own camera

- **Status:** Accepted (2026-12-04, owner request: two leftovers of ADR-088). Provisional until
  the Feature 2 device gate.
- **Context:** ADR-088's Consequences left two gaps. Between Stop and the merge the editor's
  stand-in for a phone camera showed the phone glyph without the "<iPhone> camera" words of the
  Preview window's placeholder (`Editor.svelte` was not touched while #44 was open). And after a
  refused start, "Record without <iPhone>" (ADR-086 D9) recorded without the phone, but the
  Preview window kept the phone's bubble for the whole recording, because the bubble followed
  `RecorderSettings.phone_camera` and that choice stays for the next recording.
- **Evidence:** `cargo test -p simple-capture-app` (`preview::bubble_tests::
  a_recording_without_the_phone_shows_no_phone_bubble_and_the_next_one_does`;
  `capture::tests::a_recording_without_the_camera_phone_lists_no_phone_camera`: the settings
  the Panel sends for "Record without" give a request with `keys_without_camera` false and no
  `remote` entry with `camera`; `editor_render::tests::the_stand_in_carries_the_preview_windows_words`).
  `cargo test -p simple-capture-player --test remote_capture`
  (`a_recording_without_the_phone_camera_points_no_overlay_at_it`: no camera overlay, no main
  camera track; `a_stand_in_shows_the_phone_camera_until_the_merge_and_follows_its_keys` now also
  checks `Composed::camera_stand_in`). `pnpm --dir ui test` (`tests/capture.test.ts`:
  `withoutPhone`, `stageSettings`, `isStageTake`, the stand-in's words). Device checks:
  docs/MANUAL_TEST.md DC16 and DC17.
- **Decision:**
  - **The bubble follows the recording, the setting stays.** "Record without <iPhone>" keeps
    working as ADR-086 D9 has it: the Panel sends this one recording's settings with the refused
    phone left out (`capture.ts` `withoutPhone`: no phone camera and no Mac camera, since a phone
    choice replaces the Mac camera in the menu; the Mac's default microphone for a phone
    microphone) and never saves them, so the choice comes back for the next recording. What
    changes is the Preview window: from Record (its countdown included) until the recording
    ends, the bubble's phone is the recording's own (`preview::bubble_phone`), taken from the
    request's settings at Record and from its `remote` entries once they are armed
    (`PreviewState.take_phone`); otherwise it is the settings' choice. A start that is cancelled
    or fails drops it and the chosen phone's bubble comes back at once. With a Mac camera chosen
    nothing changes: its bubble shows as before.
  - **The page learns it from the app.** `stage-take` (`{phone_camera}` during a start or
    recording, `null` otherwise; `preview_state.take` gives it at load) tells the Preview page
    which phone the recording has, and the page reads its settings through it
    (`capture.ts` `stageSettings`) for the bubble's outline, handles and words. The link is told
    to stop asking the left-out phone for pictures as the bubble goes.
  - **The request.** No change was needed, and it is now tested: with the phone left out,
    `capture_prepare` arms no phone camera, so `dto::with_remote` sets `keys_without_camera`
    false and `remote` lists no camera, and the recorder's layout points no overlay at the
    phone's `camera` track (D7 `set_camera_layout`). Nothing is pending for a phone camera, so
    the editor shows no stand-in.
  - **The editor's stand-in words.** `editor-frame` carries `phone{name, picture, lost}` (the
    `stage-phone` fields) while the drawn camera is the stand-in (`Composed::camera_stand_in`),
    and the editor draws the Preview window's label (`PhoneBubbleLabel.svelte`, shared by both
    pages) over the bubble, playing or not: "<iPhone> camera", with "No picture" over the
    struck-through glyph while the phone is lost, and no words over its last picture. The name
    is the one the recording saved for the phone. The stand-in is looked up every render pass
    instead of only on edits, so a phone that is lost or found redraws it.
- **Alternatives:** Clearing `phone_camera` in the settings on "Record without": simpler, but
  silently drops a choice ADR-086 D9 promises to keep. Deciding in the page from the recording
  state alone: the page cannot know which phones were armed. Copying the label's markup into the
  editor: two copies to keep equal.
- **Consequences:** During a recording the Preview window shows the camera actually recorded.
  The bubble of a recording without the phone disappears at Record (not only at the start), and
  the phone's bubble returns when the recording ends or the start is cancelled. The editor's
  stand-in reads the same as the Preview window's placeholder.

## ADR-091: Device link: progress on both sides, hashing while copying, link keys at rest

- **Status:** Accepted (2026-12-04, from the device-link review's open items; ADR-090 is taken by
  the shared-engine branch, the integrator renumbers if needed). Apple devices only; Windows and
  Linux builds do not change. Extends docs/IOS_PLAN.md G.5 (frozen) and ADR-074, ADR-076 and
  ADR-082; replaces, for the receiving side's hash check, G.5 landing step 3 "After each file the
  Mac hashes the complete file on disk" (now: the file's SHA-256 is worked out while it is
  written, with the same comparison and the same outcome). Protocol version stays 1 and no wire
  message changes in this part. Provisional until ★ Gate D6.
- **Context:** The side being copied with showed no percentage: a phone receiving a push, or a
  Mac whose Library another device copies from, only said "Connected to …". Every received file
  was read again after its last byte to hash it (`LinkClient.get` and `pullExport`, and
  `StagingInbox.finish` for pushes), which adds seconds per gigabyte at the end of each file. A
  sender hashed every file before `put_begin`, even the phone, whose `LinkHashCache` already has
  those hashes. And the Mac keeps its link key and the keys of paired devices as 0600 files in
  the app's data folder, which Time Machine backs up.
- **Evidence:** `swift test --package-path apple/SimpleCaptureKit` (new `ServedProgressTests`: a
  push reports 0 to the total on the receiving side, then its end, then `received`; a pull reports
  on the sending side, ends when marked `done`, and a video ends when sent whole; posters report
  nothing; a push cut off midway ends uncompleted and resumes above 0 under the same id; a fresh
  download reads 0 bytes back from disk and a resumed one reads only what was already there, with
  the same final hash; a damaged part already on disk still gives `shaMismatch` and is deleted;
  the staging checks the hash worked out while writing (40 000 bytes of a resumed file read
  once, nothing at `put_end`), falls back to reading the file without one, and still deletes a
  damaged file; a push given hashes reads no file to hash it, and a wrong given hash is refused
  with `error io`; the companion's `serve_progress` and `serve_ended` for a project copied from
  the Mac, a video and a received push, with the device's name and `bps`). `cargo test --locked
  -p simple-capture-app served` (`link::mac::served::*`: bytes on `link-serve-progress` without a
  `link-changed` per step, titles from the Library or the folder name, cleared when sharing
  stops). `pnpm --dir ui test` (`etaText`, `servedText`, the sheet listens to
  `link-serve-progress`). Device checks: docs/MANUAL_TEST.md LR11 to LR14.
- **Decision:**
  - **Progress where items are served (SCLink).** `LinkServerEvent` gains
    `transferProgress(ServedTransfer)` and `transferEnded(ServedTransfer, completed: Bool)`.
    `ServedTransfer{id, direction, kind, name, peer, doneBytes, totalBytes}`: `id` is the
    ADR-082 claim key (`push:<token>`, `project:<id>`, `export:<id>`), `direction` is
    `receiving` (a push) or `sending` (a project's files or a video copied from this device),
    `name` the pushed folder or file name, the project id or the video's name, `peer` the other
    device from its `hello`. A push counts what `put_begin` found staged plus each `put`'s bytes
    (a file `put_end` refuses goes back to 0); a project being copied counts the files before the
    requested one in transfer order plus the bytes sent (a pull goes through them in that order);
    a video counts from the requested offset. Progress is reported when an item starts (a resumed
    item starts above 0), at most every `Configuration.progressInterval` (250 ms) and when its last
    byte has moved. It ends `completed` when a push lands (`transferEnded` comes before
    `received`), a project is marked `done`, a video went out whole, or the connection ended
    after every byte moved; otherwise uncompleted (cancelled, refused by the receiver, or the
    connection ended early; the other device may resume it, with the same id). Posters report
    nothing. Server events now go straight into the stream, so they keep their order.
  - **`TransferRate`** (SCLink, public): bytes a second since the first sample and the seconds
    left at that pace; bytes already there when a transfer starts or resumes do not count. The
    helper's `progress` events use it, as do the new served events; the phone can use it for its
    own percentage and time left.
  - **On the Mac.** `sc-companion` emits `serve_progress{id, dir, kind, name, device?,
    device_name?, done_bytes, total_bytes, bps}` and `serve_ended{id, dir, kind, name, …,
    completed}` while serving. The app keeps them in `link-changed`'s `sharing.transfers`
    (`{id, dir, kind, title, device, from, done_bytes, total_bytes}`; the title is the Library
    project's title for a copy from this Mac, the folder name without `.sc` and a leading
    `YYYY-MM-DD HH.MM.SS ` for a received project, the file name for a video) and sends the bytes
    on their own event, `link-serve-progress` (the same object with `bps`), so the sheet's state
    is not rebuilt four times a second. Your Devices shows a row per item: "Receiving “Walk” from
    Ada’s iPhone · 120 MB of 1.2 GB · About 2 minutes left" or "Ada’s iPhone is copying “Mac
    take” · …", with a progress bar; the Mac's own copy gains the same time left. `etaText`:
    "Less than a minute left", "About N minutes left" (rounded up), "About N hours left";
    nothing while the pace is unknown or the copy is paused.
  - **Hashing while copying.** `LinkClient.get` and `pullExport` feed every written chunk into a
    SHA-256; a resumed file's bytes already on disk are read and hashed once before the request.
    `StagingInbox.openForWrite` does the same for a push (hashing the staged prefix once), the
    `StagedFileWriter` hashes what it writes, and the server hands the digest to the inbox
    (`streamed(token:path:size:sha256:)`) when a `put` has written the file's last byte.
    `finish` (`put_end`) compares that digest; without one (a restart between the `put` and the
    `put_end`, or a `put_end` on another connection) it reads the file as before. The comparison,
    the deletion of a damaged file, the one retry and every error stay as they were; only where
    the digest comes from changed. A write that fails throws as before, so the digest is never
    of bytes that did not reach the file.
  - **Pushes with hashes the sender already has.** `LinkClient.push(kind:source:hashes:progress:)`
    takes `PushHashes { file, path, size in … }`, asked once per file with its URL, the path the
    push sends it under and its size; nil reads every file as before. It is a struct, not a bare
    closure, so `push(kind:source:) { progress in … }` keeps meaning the progress closure. A
    stale hash is caught by the receiver (`put_end` → `error io`, the file is sent once more,
    then the push fails with `io`), so a cache must key on path, size and modification time, as
    the phone's `LinkHashCache` does.
  - **Link keys at rest (stopped for the owner).** The requested storage, generic password items
    with this-device-only accessibility and no iCloud sync, is only honoured by the data-protection
    keychain (`kSecUseDataProtectionKeychain`); the file-based login keychain ignores
    `kSecAttrAccessible`, is itself backed up by Time Machine, and ties items to the code
    signature of the binary that made them, so every rebuilt or ad hoc signed `sc-companion` would
    raise a keychain access dialog (and steal focus). On macOS the data-protection keychain needs
    an application identifier or `keychain-access-groups` in the process's entitlements (checked
    on this Mac: a binary built without entitlements gets `errSecMissingEntitlement`, -34018, from
    `SecItemAdd` with `kSecUseDataProtectionKeychain`, and nothing is stored). The keys
    live only in `sc-companion`, whose entitlements are exactly `app-sandbox` + `inherit` (an
    inheriting helper may carry no other key, ADR-076), and the direct-distribution app's
    `entitlements.plist` has no application identifier either. Moving the keys into the app
    process instead would break G.5's rule that keys never pass through Rust. So this needs an
    entitlements decision (for example a non-inheriting helper with its own application
    identifier and keychain group, or keys moved into the app with the identifier added to
    `entitlements.plist` and a provisioning profile for the direct build), which C.3 reserves for
    the owner. Nothing was changed; the question is in docs/STATUS.md. The keys stay 0600 files in
    a 0700 folder.
- **Alternatives:** Progress as a separate stream beside the events (two streams to keep in
  order); a `transferProgress` per data frame (thousands of events a second on a fast link);
  hashing on a background reader after each file (the same bytes read twice, as before);
  passing a whole precomputed file list to `push` (the caller would have to repeat the link's
  file rules); a bare closure parameter for the hashes (it would take the trailing progress
  closure of every existing call, including the phone's).
- **Consequences:** The iOS repo adopts this after `just engine-bump`: its exhaustive `switch`
  over `LinkServerEvent` needs the two new cases (show the percentage of what is being received
  or copied from the phone, and clear it on `transferEnded`), and it can pass `PushHashes` from
  `LinkHashCache` to `push`. Older peers see no difference: nothing on the wire changed. The Mac's
  link keys stay in files until the owner decides on entitlements.
- **Update (2026-12-04, second pull request): a key for each pair, so Forget revokes.** Replaces,
  for devices that pair with this build on both sides, docs/IOS_PLAN.md G.5 "Security" (normal
  mode: identity `sc-link-1`, key = the phone's link key) and "Keys" (one link key per device;
  only "Forget all Macs" stops a forgotten Mac), and ADR-076's "each keeps its ONE long-term link
  key" and its rejected alternative "a separate key per pair", which the review asked for.
  Protocol version stays 1: every change is an optional key or a feature.
  - **Why.** With one link key per device, every device paired with it holds the same key.
    Forgetting a device deleted only this side's record; the forgotten device kept the key and
    could still connect, and the only cure, replacing the key, unpaired everyone.
  - **Pairing (feature `pair_keys`).** A pairing listener of this build lists `pair_keys` in
    `hello_ok.features`; a client with an identity sends `pair{…, epk, features:["pair_keys"]}`.
    When both have it, the ADR-076 X25519 exchange (same code secret, salt, transcript) derives
    `OKM = HKDF-SHA256(ikm: X25519 secret, salt: SHA-256("sc-pair-2 salt\0" ‖ code secret),
    info: "sc-pair-3 keys\0" ‖ transcript, 72 bytes)`: bytes 0–31 confirm, 32–63 are the pair's
    secret, 64–71 its key id (16 lowercase hex digits). The server answers `pair_ok{…, epk,
    confirm, key_id}` with no `sealed` and no `key`; the client checks the confirmation
    (HMAC-SHA256 over `"sc-pair-3 confirm server\0" ‖ transcript`) and the key id, saves the
    peer, and sends `pair_done{confirm}` with its own (`…client\0`); only a confirmation that
    checks out makes the server record the client (`pairedBothWays(Peer)` with `keyID`), else
    `pairingFailed("bad_key")`. No link key crosses, so a later pairing never hands anyone a key
    another device also holds. Either side without the feature pairs the ADR-076 way (or G.5),
    exactly as before.
  - **Connecting.** A client connects with TLS-PSK identity `sc-link-2.<key id>` and
    `PSK = HKDF-SHA256(ikm: pair secret, salt: "sc-link-2 psk", info: server device id, 32
    bytes)` (golden: secret 00…1f, server `89abcdef00112233445566778899aabb` →
    `c9d64d6e…31ede`, computed independently with Python). Network.framework takes several PSKs
    on one listener and picks by the identity the client sends (an unknown identity fails with
    "unknown PSK identity", a wrong key with "bad MAC"; checked on this Mac), so the identity
    tells the server which key to use. It names a random key id, not a device id, so the
    handshake, which is in the clear, does not say which device is connecting. Because the PSK
    depends on the server's id, a connection redirected back to the device that made it fails.
    In `hello` the client sends `key_id` and `key_proof = HMAC-SHA256(PSK, "sc-link-2 hello\0" ‖
    EKM)`, EKM being the session's 32-byte TLS exporter value (label `EXPORTER-sc-link-2`). The
    server has no API to learn which PSK the handshake used, so the proof binds the connection
    to one pair: the server checks it against the named key, refuses a `hello` whose
    `device_id` is not that pair's device, and from then on takes the device id from the key
    (so remote control and capture takeovers, ADR-082/085/086, can trust it). A proof cannot be
    replayed on another session. TLS session resumption and tickets are now off on both sides:
    a resumed session skips the PSK, so a revoked device could otherwise come back on a cached
    one (the tests caught exactly that).
  - **Accepting.** `LinkServer.Configuration` gains `pairKeys: [LinkPairKey]`,
    `acceptsLinkKey` (default true) and `offersPairKeys`; `setKeys(pairKeys:
    acceptsLinkKey:)` replaces the listener on the same port (a listener's keys are fixed when it
    is made; accepted connections outlive it) and at once closes open connections made with a key
    no longer accepted. A connection without `key_id` is refused at `hello` once the link key is
    no longer accepted. `PeerStore.serverKeys()` gives both: every peer's pair key, and whether
    any peer was paired before pair keys (`Peer.usesLinkKeys`).
  - **Forget and migration.** Forgetting a device deletes its pair key on this side and calls
    `setKeys`: its open connection ends and the next handshake fails. A device paired before
    keeps its link key and keeps working, both ways, until it is re-paired or forgotten; this
    device keeps accepting its own link key while any such device is paired. When the last one
    goes, the link key stops being accepted (so every forgotten old-way device is locked out
    too) and the Mac makes a new one (`LocalDevice.replaceLinkKey`), so a later old-way pairing
    hands out a key no forgotten device holds. A device paired the new way never connects with,
    and is never given, the link key. Re-pairing an old-way device replaces its record (same
    device id) with a pair-key one.
  - **Storage.** `Peer` gains `key_id` (optional in `peers.json`; files without it read as
    before). With `key_id`, `key` is the pair's secret; without, the other device's link key.
    `Peer.credential` (`LinkCredential.linkKey` / `.pairKey`) is what to connect with;
    `LinkClient.connect(to:credential:options:)` and `LinkTransport.connect(to:credential:)`
    replace the key-only forms (`connect(to:key:options:)` stays). `PairedPeer.keyID`.
  - **Opt-in.** `Configuration.offersPairKeys` and `LinkClient.Options.usesPairKeys` default to
    false, so an app that takes this engine without storing key ids keeps pairing the ADR-076
    way instead of saving a pair secret as if it were a link key. `sc-companion` turns both on
    (its pairing listener and `SystemLinkTransport`); the iPhone app turns them on when it adopts
    the rest.
  - **Cross-version compatibility (owner rule, 2026-12-04; also in CLAUDE.md).** Every Mac and
    iOS version keeps working with every other, older or newer. Protocol version stays 1; changes
    are additive and flag-gated (optional keys, new features); no field is removed, renamed or
    changed in meaning; unknown keys and values still decode; golden bytes of existing messages
    are unchanged (the old entries of `MessageTests` pass untouched). Part 1 of this ADR changes
    nothing on the wire: progress events, hashing while copying and `PushHashes` are local to
    each device. Pair keys turn on only when both sides advertise `pair_keys`; otherwise a
    device of this build pairs and connects the ADR-076 (or G.5) way, and pairings made before
    keep working. Forget revokes only where both sides have pair keys: `sc-companion`'s
    `devices[]` carry `pair_key` (false for a device paired the old way), and Your Devices then
    says under "Forget …": "Paired by an earlier version of simple-capture: forgetting it here may
    not stop it reaching this Mac. To fix that, update simple-capture on it and pair again." Old-peer
    tests: `CompatibilityTests` (a G.5-style client against a server of this build holding pair
    keys: same `hello_ok.features`, list, pull, export pull and push; a client of this build
    against a server without `pair_keys`: pairs the old way, connects with the link key, pulls and
    pushes with given hashes) and `PairKeyTests.testOlderDevicesStillPairTheOldWay` (each side
    older in turn).
  - **Security reasoning.** Revocation: a forgotten device's pair key is gone from the server's
    TLS configuration, so it fails the handshake; it never held the server's link key (new
    pairings hand none out), and the link key itself is retired once no old-way device needs it.
    Pairing keeps ADR-076's properties: a recorded pairing session plus an offline guess of the
    code yields the TLS session but not the X25519 secret, hence not the pair secret; an active
    attacker must know the code within its 120 s and three tries. Confirmations on both sides
    bind the key id and transcript, and the client's confirmation arrives only after it saved the
    peer, so a client that did not derive the same secret is never recorded. A paired device
    cannot pose as another (`key_proof`), and the in-the-clear identity reveals only a random id.
    What stays: no forward secrecy for normal sessions (as G.5: whoever later learns a pair
    secret can read recorded sessions of that pair); a device keeps working with another until
    one side forgets it; an old-way device still shares one key with every other old-way device
    until the last of them goes.
  - **Mac helper.** `serve_start` serves with `PeerStore.serverKeys()`; after `pair_begin` or
    `pair_enter` pairs and after `forget`, the helper replaces the link key when the last old-way
    device went and calls `setKeys`. `sc-link-fixture` and `SC_LINK_KEY` keep the link key (test
    hooks).
  - **Evidence:** `swift test --package-path apple/SimpleCaptureKit` (`PairKeyTests` 9: golden
    PSK and proof; pairing the new way makes one key both keep and hands over no link key, twice
    gives two keys; an older device on either side pairs the old way; each side connects to the
    other with the pair key and not with a link key or a wrong secret; a key opens only the
    device it was made for; forgetting closes the open connection and fails the next handshake;
    an old-way device works until the link key is no longer accepted, then its connection ends
    while pair-key connections stay and the listener comes back on the same port; `hello` must
    prove the named key on this session, a proof from another session or a claimed id of another
    device is refused, and a pair-key connection must name its key; `pair_done` without the
    client's confirmation records nothing. `MessageTests` golden bytes for `hello.key_id/key_proof`,
    `pair.features`, `pair_ok.key_id`, `pair_done.confirm`. `PeerStoreTests`: old files read,
    `key_id` kept, `serverKeys`. `ServeAndEnterTests`: a phone of this build pairs by a typed code
    with a pair key, each reaches the other with it and not the link key, `forget` ends its
    connection and refuses the next; forgetting the last old-way device retires and replaces the
    link key while a pair-key device stays connected; an older phone still pairs the old way).
    `MutualPairingTests` now runs as an ADR-076 server (`offersPairKeys: false`), keeping that
    path covered. `cargo test --locked -p simple-capture-app loopback` and `-p
    simple-capture-helpers --test companion_link` with the release helper (the second Mac in the
    loopback run is paired the old way in `peers.json`). Device checks: docs/MANUAL_TEST.md
    LR15 to LR18.
  - **Alternatives:** Keeping one link key and rotating it on every Forget (every other device
    would have to pair again); a per-pair key checked only in `hello` behind the shared TLS key
    (a forgotten device could still finish the handshake, and a legacy-looking `hello` would get
    in); the client's device id as the PSK identity (sent in the clear, it would name the device
    to anyone listening); one listener per paired device (one port and one Bonjour service each);
    a PAKE (still not in CryptoKit).
  - **Consequences (what the iPhone app must adopt after `just engine-bump`):** turn on
    `offersPairKeys` (its pairing listener) and `usesPairKeys` (its `LinkClient.Options`); store `key_id`
    beside each paired device and keep the pair secret in its Keychain item (the `peerKey`
    slot); build `LinkServer.Configuration(pairKeys:acceptsLinkKey:)` from them (`acceptsLinkKey`
    = any device without `key_id`, including G.5 Macs paired one way) and call `setKeys` after
    every pairing and Forget; connect with `LinkClient.connect(to:credential:options:)` using
    `.pairKey(LinkPairKey(id:secret:deviceID:))` for such devices; take `keyID` from
    `pairedBothWays` and from `LinkClient.pair`'s result; on Forget, delete that key and, when no
    device without `key_id` remains, replace its own link key (`LinkKeyStore.replace()`); "Forget
    All Devices" stays as it is. Until it does, a phone of the previous build pairs with this
    Mac the ADR-076 way and keeps working.
- **Update (2026-12-04): names follow a renamed device.** The iPhone app lets the person rename
  the device (iOS ADR-081); the new name travels only in the existing `device_name` of `hello`,
  `hello_ok` and pairing, and as the Bonjour name, so nothing on the wire changes. The Mac's
  `PeerStore.update(deviceID:name:model:)` keeps a paired device's new name and model (an empty
  or absent value, as an older device sends, keeps the stored one; an unknown device is not
  added). `sc-companion` calls it with `hello_ok` whenever it connects to a paired device, and
  with `hello` when a paired device connects to it (`identified`); a change is saved and
  `devices` is sent again, so Your Devices, the recorder's phone menus and Handoff's messages,
  which all read that list, show the new name at once. A device paired with a pair key is
  renamed only by a connection that proved its key (`ConnectedPeer.pairKeyID`, new and
  optional), so another paired device cannot relabel it; an old-way device's name follows what
  it says, as its identity always did. Evidence: `PeerStoreTests.testANewNameOrModelIsKeptAndAnEmptyOneIsNot`,
  `LinkCompanionTests.testARenamedPhoneIsListedUnderItsNewName`,
  `ServeAndEnterTests.testADeviceConnectingUnderANewNameIsKeptUnderIt`.

## ADR-090: One copy of the logic the Mac and the phone share

- **Status:** Accepted (2026-12-04). Follows ADR-084's pattern (`sc_core::landing`) and the
  owner's rule of 2026-12-04: every Mac and phone version keeps working with every other one. Replaces,
  once the phone moves its engine pin, the phone's ports listed in its `docs/PORTED_FROM.md` for
  `app/src/captions.rs` (all but recognition), `app/src/library.rs`, `app/src/exports.rs`,
  `app/src/dto.rs` (`export_state`, `export_progress`, `recovery`), `app/src/stage.rs` (`fit`)
  and the bitrate target of `crates/export/src/encode.rs`. The project format and every JSON
  shape are unchanged.
- **Context:** The iPhone and iPad app's Rust (`simple-capture-ios` `rust/sc-mobile`) carried
  copies of Mac app code: the captions track choice, WAV, cache and caption items; the Library
  listing; the export store, options and estimate; three event shapes; the preview's `fit`; and
  the bitrate a bitrate-only encoder is given. The copies had started to drift: the phone wrote its
  own WAV header, kept its own `INCOMING` constant, skipped the transcript version check for a
  cached transcript, and applied a 0.7 HEVC gain the Mac's table did not name. Every Mac change
  had to be ported by hand.
- **Evidence:** `cargo test --locked -p simple-capture-core captions:: library::`
  (`captions::editor::tests`: cache, apply in one undo step, an edit keeps the caption key,
  remove, regenerate after a cut, a take's microphone is not the recording's sound, no sound,
  another device's captions, locales and a bad transcript refused, the reveal; `library::tests`:
  unreadable folders listed, `.sc-incoming` skipped, a device marker at the top level,
  `project_in`); `cargo test --locked -p simple-capture-decode --test speech_wav` (16 kHz mono
  16-bit in recording time, every track of the kind mixed, take microphones and too long
  refused); `cargo test --locked -p simple-capture-export --test export_store --test
  export_poster` and `--lib` (`dto::tests`, `encode::tests::the_bitrate_target_follows_the_tier_and_hevc_needs_less`);
  `cargo test --locked -p simple-capture-record --lib recovery::json`;
  `cargo test --locked -p simple-capture-geometry --test geometry_fit`; the compatibility checks
  `captions::editor::tests::a_captioned_project_saves_in_the_version_1_shape_older_apps_read`
  (schema 1, the G.7 caption and output markers parse with no other keys, and the items load
  back) and `export_store::an_older_app_reads_the_store_and_a_newer_ones_keys_are_kept` (the
  store parses with the pre-ADR-090 shape, every settings key present; unknown keys at the top,
  in a format's settings and in a preset survive `remember` and `save_preset`); no golden
  fixture changed; the Mac's own
  `cargo test --locked -p simple-capture-app` (captions with the fake recognizer, dto, import,
  link and document tests that list the Library) unchanged and passing; `scripts/ci/ios-check.sh`.
- **Decision:**
  - **Captions** (`sc_core::captions`, the existing module): `TRACK_ORDER`, `track_name`,
    `parse_track`, `choose_track` (camera-take tracks skipped), `resolve_track`, `check_locale`,
    `wav_path`, `transcript_path`, `cached_locales`, `read_cached`, `check_transcript`,
    `save_transcript` (checks, then writes `thumbs/transcript-v1-<track>-<locale>.json`),
    `caption_style`, `words_anim`, `caption_items`, `with_captions`, `apply_transcript` and
    `apply_cached` (one sealed undo step: `(count, changed)`), `remove_all` and `status` (the
    Captions panel's keys, without `busy`, which the Mac adds). The WAV is
    `sc_decode::speech::write_wav(decoder: Arc<dyn Decoder>, dir, project, track, len_ns)` with
    `SAMPLE_RATE` 16000, written by `sc_helpers::wav::WavWriter` (`sc_decode` now depends on
    `sc_helpers`, a workspace crate). Recognition stays in each app: the Mac's `sc-companion`
    helper and fake recognizer, the phone's Speech framework.
  - **Library** (`sc_core::library`): `ProjectSummary`, `summarize`, `list`, `latest_editable`,
    `project_in`, `INCOMING`. Folders whose project does not load are listed as `unreadable` and
    `.sc-incoming` is never listed (both already the Mac's behaviour). A device's own marker goes
    in the new `ProjectSummary::extra` map, flattened into the summary and empty on the Mac, so
    the Mac's JSON is unchanged: the phone puts `on_mac: true` there when its `.on-mac.json`
    marker is in the folder. `free_folder_name` and the marker stay phone-side. The poster is
    `sc_export::poster::poster(dir, decoder)` (and `poster_path`), since drawing it needs the
    renderer.
  - **Export sheet** (`sc_export::store`): `ExportStore` (its `folder_bookmarks` exists on macOS
    only, as before), `NamedSettings`, `format_key`, `store_path`, `load`, `save`, `remember`,
    `save_preset`, `delete_preset`, `availability(encoder_ok, gifski)`, `named_encoder_ok`,
    `options(project, dir, data, available, formats)` and `estimate(project, dir, settings,
    out_path, now, allowed)`. A device that exports fewer formats passes them: `formats` adds the
    `formats` key to the options, and `allowed` checks the normalized settings before the
    estimate (the phone's `phone_format_ok` and `PHONE_FORMATS` stay in the phone). Folder access,
    `choose_folder`, the file actions and starting the export stay in each app.
  - **Small shared pieces:** `sc_export::dto::{export_state, export_progress}`,
    `sc_record::recovery::report_json`, `sc_geometry::even_fit` (the Mac's `stage::fit`), and
    `sc_export::target_kbps(quality, video, canvas, fps)` with the now public `SOFTWARE_BPP` and
    `HEVC_GAIN` (0.7). The Mac's software H.264 encoder uses `target_kbps`; its result for H.264
    is the old `software_kbps` exactly. `sink::show` is not shared: the Mac's sink publishes
    through its live hub and the phone's is one `Compositor::present` call.
  - **Every version reads every other's files.** The project format, caption items and markers,
    `export.json` and every JSON shape that reaches the pages or Swift are unchanged or only
    added to, and a version that does not know a key keeps it: `ExportStore`, `NamedSettings`
    and `ExportSettings` gain a flattened `extra` map, so a newer version's keys (and the Mac's
    `folder_bookmarks` on a platform without that field) are written back as they were read.
    `ProjectSummary::extra` and an empty `extra` add nothing to the JSON.
  - The Mac's modules keep their names as thin re-exports (`library`, `stage::fit`,
    `dto::recovery`), so callers are unchanged.
- **Alternatives:** Generating the phone's copies from the Mac's files (still two compiled
  copies, and the phone's differences become patches); a new `sc-shared` crate (another crate
  for code whose dependencies already sit in `core`, `decode` and `export`); passing the phone's
  format check as data (format, codec and sound lists) instead of a closure (cannot carry the
  phone's sentence).
- **Consequences:** Once the phone moves its pin and calls these, a Mac change to any of them
  reaches the phone with no port. For the phone, behaviour changes slightly: a cached transcript
  is version-checked before it is applied (the Mac's rule); its bitrate is
  `target_kbps(...) * 1000`, rounded to the whole kbps instead of the whole bit per second (under
  0.5 kbps different); `status` and the WAV are the Mac's byte for byte (they already matched).
  On the Mac, Windows and Linux the only change is that unknown `export.json` keys are kept
  instead of dropped. A future export setting must be a new optional key: a value an older
  version cannot parse (a new `Format` or codec in `per_format` or a preset) still makes that
  version read the whole store as empty, as before this ADR, so such a value is written only
  once both sides understand it.

## ADR-092: Import Video and blur boxes on the Mac, as on the phone

- **Status:** Accepted (2026-12-04).
- **Context:** The iPhone and iPad app imports any video as a new project (iOS ADR-028, ADR-063:
  Photos, Files, drag and drop) and has a blur-box list with a Draw Box mode (iOS ADR-045,
  `BlurPanel.swift`, `TextBlurOverlay.swift`). The Mac only added `.sc` folders ("Add from
  folder…", opening a package) and only made blur boxes with B or the toolbar, with no list.
- **Evidence:** `crates/av-apple/tests/import.rs` writes a landscape clip with the recorder's
  writers, turns it portrait with a composition track's `preferredTransform`, adds 44.1 kHz mono
  sound, and checks the import is 240×320 with the white half on top, 60 frames at exact 1/30 s
  steps and about 96 000 sound frames (48 kHz) for two seconds; cancel and refusal cases too.
  `app/src/video_import.rs` tests a clip becoming a finalized Library project (title, tracks,
  length, segment, EDL, host times, nothing left in `.sc-incoming`) and that cancel, too little
  space and an unreadable file leave nothing. `ui/tests/import_video.test.ts` and
  `ui/tests/editor.test.ts` cover the Library wiring and the blur helpers.
- **Decision:**
  - **The phone's conversion rules** (iOS ADR-028 rules 1–5, 8) run in `sc_av_apple::import`,
    shared Apple code: an `AVVideoComposition` applies the track's `preferredTransform` moved to
    the origin, scales the long side to at most 3840, rounds to even sizes, renders a whole
    frame rate clamped to 1…60 (30 when unknown) and converts to SDR BT.709 (HDR tone-mapped by
    AVFoundation); every sound track is mixed to 48 kHz stereo float. The frames and sound go
    through the recorder's own `VideoWriter`/`AudioWriter` (HEVC at the recorder's bits per
    pixel, AAC 192 kbit/s, 1 s fragments), first frame at file time zero, earlier sound
    trimmed. Free space: 500 MB plus the estimated tracks, with the shortfall in the message.
  - **The project** has the phone import's shape: one segment `s0` from the source "Imported
    video" (`mac:import`), `screen-000` and, with sound, `device_audio`; provenance
    `recording.extra.mac = {"origin":"import","kind":"video"}` (the phone writes `extra.ios`
    for its own imports; the Mac does not claim to be the phone).
  - **Where it is built:** in `<Library>/.sc-incoming/<id>.part/`, finalized there, then moved
    into the Library with one rename to a name made as `create_project_dir` makes one. The
    Library never lists a half-made import; a crash leaves a `.part` folder that
    `import::sweep` removes; a failure or Cancel deletes it.
  - **Title:** the file's name without its extension, at most 100 characters ("Video" when
    empty). The phone titles every import "Video" because Photos gives no name; on the Mac the
    file name is what the person knows the clip by.
  - **Entry points:** File › Import Video… (⌘I), a Library footer button "Import Video…" next to
    "Add from folder…", and dropping files on the Library window (videos are imported, `.sc`
    projects are added as when opened). MP4, MOV and M4V. One import runs at a time; others
    wait in a queue. The Library shows "Preparing “name”… n%" with a bar and Cancel (which also
    drops the queue); a new project is selected when it lands, as "Add from folder…" does. The
    phone opens the editor; the Mac keeps the Library's behaviour.
  - **Blur boxes** get an inspector tab, Blur, between Text and Camera (the Mac's tabs, where
    the phone has a tool sheet), with the phone's words: Add Box, Draw Box / Cancel Drawing,
    "Drag across the preview over what to hide.", the explanatory note, "On the Timeline" rows
    ("Blur box"/"Black box" and where each first shows, or "Not on the timeline"), and for a
    selected box ‹ All Boxes, Look (Blur/Black), Shows start – end, the Blur lane hint and
    Delete Box. Selecting a box anywhere (preview, lane, list, B) shows this tab.
  - **Draw Box** is a mouse drag over the screen picture (shaded, crosshair) drawing a dashed
    box; release adds a box from the playhead covering it (`drawnRect`, sides at least 2 %) and
    turns drawing off. A click without a drag adds nothing and stays armed; Escape, Clear
    Selection and Cancel Drawing turn it off; arming pauses playback, as on the phone. The
    phone's VoiceOver "double-tap adds a box in the middle" is Add Box and B on the Mac.
- **Alternatives:** Remuxing the file without re-encoding (keeps rotation metadata and HDR the
  editor does not handle, and variable frame rates). An `AVAssetExportSession` (cannot write
  through the recorder's writers). Building in place in the Library (shows a "recording" item
  during the import). A floating blur panel like Remove Silences (the box list belongs with the
  selected item's inspector). Drawing on any preview drag without a mode (would steal the
  drags that move the camera bubble and text).
- **Consequences:** Imports cost a full re-encode (slow for long 4K clips). The import is
  macOS-only (`cfg(target_os = "macos")`); Windows and Linux builds are unchanged. A Mac-made
  import sent to a phone is an ordinary project there, without the phone's `extra.ios` marker.

## ADR-093: The shared store subtitle stays "Screen Recorder & Editor"

- **Status:** Accepted (2026-12-04; ADR-090 to ADR-092 are taken by other open branches, the
  integrator renumbers if needed). Replaces docs/IOS_PLAN.md (frozen) Part A.3's "Before M11:
  Change the shared App Store subtitle" owner step and the rule of Part I trap 33 ("the owner
  changes the shared subtitle before the first iOS submission"). The plan's other store rules
  stay.
- **Context:** The Mac and the iPhone and iPad apps share one App Store record (bundle ID
  `com.simplecapture.desktop`), so they share its name, subtitle, privacy policy URL, categories
  and age rating, and `appstore/` sets them on every Mac release. The plan assumed the phone app
  would only edit, so "Screen Recorder & Editor" would be untrue of it. Since the iOS repo's
  ADR-058 (2026-12-03) the phone app records the screen (a broadcast upload extension: the
  entire screen or a selection, with the microphone and the apps' sound) and edits it.
- **Evidence:** simple-capture-ios `docs/DECISIONS.md` ADR-058 and its `docs/MANUAL_TEST.md`
  "Screen recording"; `appstore/metadata/en-US/subtitle.txt` is "Screen Recorder & Editor" (24
  of 30 characters). The other shared fields were checked against both apps on 2026-12-04:
  categories Photo & Video and Productivity fit both; every age-rating answer is still "none" or
  "no" (the device link, AirDrop and Handoff only move the person's own recordings between their
  own devices: no messaging, user-generated content, web access or location); the privacy URL is
  `docs/PRIVACY.md`, which covers both apps.
- **Decision:** Keep the subtitle as it is, in this folder and in App Store Connect. Store text
  for either app may say it records the screen.
- **Alternatives:** "Record and Edit Videos" or "Video Recorder & Editor" (the plan's examples):
  vaguer for the Mac, where screen recording is the main use, and no longer needed.
- **Consequences:** No subtitle change before the first iOS submission. On the iOS side the
  same conclusion is its ADR-075 (release branch, 2026-12-04): `appstore/ios/check.py --release`
  now checks the shared name and subtitle against its listing rules instead of failing on
  "Screen Recorder & Editor", and its `docs/RELEASING.md` says the subtitle stays.

## ADR-094: The Mac's link folder is left out of backups

- **Status:** Accepted (2026-12-05, the owner's answer (d) to ADR-091's "Link keys at rest"
  question in docs/STATUS.md). Adds to ADR-091; the keys stay 0600 files in a 0700 folder.
- **Context:** `<data>/link`, the `sc-companion` state folder (`crate::link::state_dir`), holds
  this Mac's `mac_id`, `device_id` and `link_key` and `peers.json` with every paired device's
  pair key or link key. They are per-device secrets. The folder is inside the app's data folder,
  which Time Machine backs up, so restoring a backup onto another Mac (Migration Assistant, or a
  second Mac set up from the same backup) would give it the same identity and keys: two Macs
  answering as one paired device. Keychain storage needs entitlements the inheriting helper may
  not carry (ADR-091).
- **Evidence:** `swift test --package-path apple/SimpleCaptureKit --filter LinkCompanionTests`
  (`testStateFolderIsLeftOutOfBackups`: a folder the link makes, a folder an older build made
  without the flag, and one only `identity` made all read back
  `isExcludedFromBackup == true` through a fresh `URL`'s resource values; the folder is 0700).
- **Decision:** `LocalDevice.prepare(stateDir:)` makes the folder (0700) if needed and sets
  `URLResourceValues.isExcludedFromBackup` (`NSURLIsExcludedFromBackupKey`, the sticky
  `com_apple_backup_excludeItem` attribute Time Machine and other backup tools honour) on it.
  It runs when `LinkCompanion` starts, when `sc-companion identity` runs and before every key
  file is written. Setting it again is harmless, so a folder made by an older build gets it on
  the next launch. Only the Mac's helper does this: the phone keeps its keys in its own Keychain
  (iOS repo), and Windows and Linux have no device link.
- **Alternatives:** The options (a) to (c) in docs/STATUS.md (a non-inheriting helper with its
  own keychain group, keys in the app process, the login keychain): each needs an entitlements
  change, breaks G.5's "keys never pass through Rust", or prompts whenever the helper's signature
  changes. Excluding only the key files: `peers.json` holds keys too, and a backed-up identity
  without its key is no use.
- **Consequences:** A Mac restored from a backup, or a new Mac set up from one, starts with a new
  identity and no paired devices; each device is paired again (a code, under a minute), and its
  old entry for that Mac no longer connects and can be forgotten there. `link-cache` (posters, partial copies) is not
  secret and stays as before. docs/PRIVACY.md says the keys are left out of backups; manual
  check DL34.

## ADR-095: Permission screens say Continue, never Allow

- **Status:** Accepted (2026-12-22).
- **Context:** App Review rejected 0.1.0 (4) under guideline 5.1.1(iv): a custom message before a
  permission request had an "Allow…" button. Apple asks for a neutral word such as Continue or Next,
  and for an app that explains a permission without pushing people to give it.
- **Decision:**
  - The button that leads to a macOS permission request says **Continue**. Other screens state what
    a feature needs ("Listing windows and apps needs Screen Recording permission.") and never tell
    people to allow, grant or enable it.
  - Asking for a permission never opens System Settings by itself. macOS's own prompt offers it, and
    **Open Settings…** in the Permissions window is there for later.
  - `ui/tests/permission-wording.test.ts` checks the wording on every platform's screens.
- **Alternatives:** no window before the request (the explanation helps people decide, and Apple
  allows it).
- **Consequences:** the iPhone and iPad app follows the same rule. ADR-060 to ADR-094 are on the 0.2.0
  line; this one was written for 0.1.1 and carried into it.

## ADR-096: A project sent back takes the original's place

- **Status:** Accepted (2026-12-23), asked for by the owner. Extends ADR-074 (`push`) and ADR-084 (the
  landing rule). The project format and link protocol version 1 are unchanged.
- **Context:** A Mac project copied to a phone, edited there and sent to the Mac landed as a second
  project beside the original. The owner wants the edited version to replace it, with a backup.
- **Evidence:** `cargo test --locked -p simple-capture-core --lib landing::` (replaced and kept in the
  bin, sent back twice, changed, gone, in use, a Trash that fails); `cargo test --locked
  -p simple-capture-app link::` (the app's answers); `SendBackTests` over loopback, including a new
  client with an older device and an older client with a new device; `ServeAndEnterTests`; the golden
  bytes of every earlier message are unchanged.
- **Decision:**
  - A device that can do this lists `send_back` in `hello_ok.features`. The sender then adds
    `replaces`, the original's project id (its copy's `imported_from.project_id`), to `put_begin`. A
    device without the feature is not sent the key and lands a copy, as before.
  - `sc_core::landing::land_back` is the one rule for the Mac and the phone. The original is replaced
    only while its `rev` equals the copy's `imported_from.rev`, that is, unchanged since it was copied.
    It first moves to the Trash (Recently Deleted on a phone); the replacement keeps its `id`, its own
    `imported_from` and, with the same title, its folder.
  - Original changed or deleted: the project lands as a copy by the ADR-084 rule and
    `put_commit_ok.kept` says `changed` or `gone`. Original open in the editor or exporting:
    `error not_ready`, nothing changes and what was sent stays staged, so a retry sends nothing twice.
  - After replacing, `put_commit_ok` has `replaced` and the project's new `rev`. The sender stores it in
    its copy's `imported_from.rev` (`landing::based_on`), so the copy can be edited and sent back again.
  - Files the original already has (same path, size and SHA-256) are cloned into staging instead of
    sent, so sending back an edit moves little more than `project.json`. Clones are hashed like any
    other staged file.
  - Update (2026-12-23, after an adversarial review): the original is compared by a stamp (sizes,
    modification times and the bytes of `project.json`) taken before its files are read and checked
    again just before the swap. The last check and the swap run while no project can be opened or
    exported (`AppCore::opening`; the phone's engine does one thing at a time). So an edit saved while
    the files were being hashed lands the project as a copy, and the `rev` in an `already` answer
    never covers an edit the sender does not have. The new `project.json` is written and hashed
    before the original moves, so a full disk leaves the original where it was.
  - A replaced original that is put back has the `id` its replacement kept. Listing the Library
    (`landing::separate_ids`) gives every project but the one changed last a fresh `id`, so a
    device that asks for a project gets the one it chose.
- **Alternatives:** replacing without comparing `rev` (loses edits made on the Mac); merging the two
  edits (no sound rule for two timelines); asking on the Mac first (nobody may be at it; the Trash
  gives the same safety); closing the Mac's editor (takes the project away from someone using it).
- **Consequences:** a paired device can now change what the Library shows, always recoverably. If the
  reply is lost after replacing, an identical retry answers `already` with the `rev`; edits made
  before that retry land as a copy. A project recorded on the phone, copied to the Mac and edited again
  on the phone still lands as a copy: the phone's project is the original there.

## ADR-097: A recorded camera take is never thrown away by an error

- **Status:** Accepted (2026-12-23), asked for by the owner. Extends ADR-080. The project format is
  unchanged.
- **Context:** The Mac editor deleted a take's files whenever adding it failed (a full disk, a project
  closed meanwhile), when the window was closed while recording, and at the next take after a crash. An
  autosave that was writing while a take arrived could write the project back without it.
- **Evidence:** `cargo test --locked -p simple-capture-core --lib takes::` and `landing::`; `cargo test
  --locked -p simple-capture-record --test camera_take` (a take cut off mid-recording is repaired and
  added); `cargo test --locked -p simple-capture-app editor_take`; `ui/tests/takes.test.ts`.
- **Decision:**
  - `.takes/take.json` (`sc_core::takes::TakeNote`) holds the playhead the take started from and when the
    timeline was heard, so a take can be added at any later time. `.takes/` is removed only when the
    take is in the project, when it is deleted by hand, or when it never got past the countdown.
  - A take that is not in the project is listed as `kept_take` in the editor's state, and the editor
    offers **Add Take** and **Delete…** above the status line. Recording another take waits for that.
  - Stop, the timeline's end, a recorder that stops itself (disk, sleep, an error) and Add Take run the
    same steps. A recording cut off by a crash is repaired first, as recordings are.
  - If the take can't be placed, its files go back to `.takes/`. If the timeline is now shorter than where
    it was recorded, it goes to the playhead.
  - Autosave notices that the project changed during its write and saves again.
  - A project replaced by a sent-back version (ADR-096) hands its `.takes/` on to it.
- **Alternatives:** adding the take when the window closes (it would change a project nobody is
  looking at, with nothing to undo it with); a folder outside the project (it would have to follow
  renames and deletions).
- **Consequences:** a kept take uses disk space until it is added or deleted. Copies to other devices
  leave it out, like every dot folder. Older versions ignore it and delete it at their next take.

## ADR-098: New recordings can be captioned by themselves

- **Status:** Accepted (2026-12-23), asked for by the owner. Extends ADR-079 (captions). The project format
  is unchanged: the captions are the ones the panel makes.
- **Context:** Captions took a visit to the editor and a few clicks for every recording.
- **Evidence:** `cargo test --locked -p simple-capture-core --lib captions`; `cargo test --locked
  -p simple-capture-app captions`; `ui/tests/captions.test.ts`.
- **Decision:**
  - A setting names the language (`auto_captions`, off at first). It is in the Panel's "When Recording
    Stops" and in the Captions panel of the editor. macOS 26 or later, like captions themselves.
  - Choosing a language whose speech model is not on the Mac downloads it from Apple then, as "Download
    from Apple" does. Nothing is downloaded later on by itself: without the model, the recording stays
    without captions and the app says why.
  - After a recording is saved, and after a phone's sound for it has arrived, the sound is recognized
    in the background. A project open in the editor gets the captions as one undo step; otherwise they
    are written to its `project.json` (`sc_core::captions::caption_closed`). A project being exported
    or recording a camera take is waited for.
  - A recording is captioned once: not when it has captions or had them removed, and not at all when no
    speech is found. "Export" after recording waits for the captions, so they are in the video.
- **Alternatives:** on by default (it uses the processor for a while after every recording, and needs a
  model); captioning every recording in the Library (much work nobody asked for).
- **Consequences:** quitting during recognition leaves that recording without captions; the panel still
  makes them.

## ADR-099: Zooms, and the screen set into the background

- **Status:** Accepted (2026-12-23), asked for by the owner. Takes "auto-zoom" and "background
  beautification" off the SPEC's out-of-scope list. Extends ADR-019 (rendering) and ADR-092 (lanes
  in recording time).
- **Context:** Text on a recorded screen is often too small to read in the finished video, and a
  bare screen recording looks plain in a frame of another shape.
- **Evidence:** `cargo test --locked -p simple-capture-core --lib zoom`; `cargo test --locked -p
  simple-capture-render` (GPU and CPU agree on zoomed, rounded and shadowed screens; a slow zoom moves
  by less than a pixel); `cargo test --locked -p simple-capture-export --test export_zoom`;
  `ui/tests/editor.test.ts`.
- **Decision:**
  - `ProjectV1.zooms` holds zooms in recording time, like blur boxes, so cuts, moves and speed changes
    carry them along. A zoom has a size (1.1 to 4 times) and a place in fractions of the screen
    picture. Zooms never overlap: an edit gives way to its neighbours. The view takes 0.7 s to move
    in and out, and moves straight across between zooms that touch.
  - `Canvas.frame` holds the space around the picture, its corner radius and its shadow, in 1080ths
    of the output's short side, so every export size looks the same.
  - Only the screen picture zooms. The camera and text stay where they are; blur boxes and click rings
    follow what they are on.
  - "Zoom to Clicks" makes zooms from the button presses in `cursor.jsonl`. It replaces the zooms it
    made before and keeps the ones the user added or changed. A setting (`auto_zoom`, off at first)
    does it for every new recording.
  - The pointer log is now kept for every recording where the system reports the pointer (macOS and
    Windows), so the choice can be made later. Our own click rings still show only when asked for.
  - Both fields are additive and left out when unused. An older version keeps them when it saves and
    shows the recording without zooms and frame.
- **Alternatives:** zooming the whole canvas (the camera would be cut off); following the pointer all
  the time (restless, and unusable without a pointer log); keyframes (a stretch with two ends is what
  the timeline already does); keeping the pointer log only when the setting is on (no Zoom to Clicks
  for recordings made before).
- **Consequences:** on Linux there is no pointer log, so zooms are placed by hand. Recordings made
  on an iPhone or iPad, and imported videos, have none either.

## ADR-100: Arrows, boxes and highlights on the screen picture

- **Status:** Accepted (2026-12-23), asked for by the owner. Takes "drawing/annotations" off the
  SPEC's out-of-scope list. Extends ADR-092 (lanes in recording time) and ADR-099 (zooms).
- **Context:** In a walkthrough people want to point at a button, box a field or mark a line of
  text. Text overlays cannot do that, and they do not follow the screen through a zoom.
- **Evidence:** `cargo test --locked -p simple-capture-core --lib annotations`; `cargo test --locked
  -p simple-capture-text --lib shape`; `cargo test --locked -p simple-capture-export --test
  export_zoom` (a box shows for its time, and moves and grows with a zoom); `ui/tests/editor.test.ts`.
- **Decision:**
  - `ProjectV1.annotations` holds shapes with two points in fractions of the screen picture, a color,
    a line width in 1080ths of the output's short side, and a stretch of recording time. Cuts, moves
    and speed changes carry them along, as they do blur boxes and zooms.
  - They follow a zoom, and their lines grow with it. They are cut off at the edge of the screen
    picture, and drawn under the text. Later ones are drawn on top.
  - Skia draws each shape into an image the size of the shape, which the renderer places like text,
    so the GPU and the CPU renderer give the same picture. A shape that has not moved is not drawn
    again.
  - A shape fades in and out over 0.15 s. There is no other animation.
  - The field is additive and left out when unused. An older version keeps it when it saves, and
    shows the recording without the shapes. A kind this version does not know is kept and not drawn.
- **Alternatives:** shapes as text items (they are placed on the canvas in timeline time, so a cut or
  a zoom would leave them behind); drawing in the shader (a second drawing path for the CPU renderer
  and for every new shape); freehand drawing (hard to edit afterwards; can be added as a kind).
- **Consequences:** shapes show only while the screen picture does, not over a full-frame camera.

## ADR-101: Copies through the person's own iCloud Drive, both ways

- **Status:** Accepted (2026-12-23) by the owner, who widened docs/IOS_PLAN.md D9.1, M12 and G.8 from
  "iPhone to Mac, App Store build only" to both directions and every signed Mac build (App Store,
  DMG, Homebrew). Built and tested against a stand-in folder; no released build offers it until the
  owner has done the Apple setup (docs/RELEASING.md, "Turning on iCloud").
- **Context:** Your Devices needs both devices on one network. A recording made on a trip should
  reach the Mac at home without an account with us or a server of ours.
- **Evidence:** `cargo test --locked -p simple-capture-core --lib cloud`; `cargo test --locked -p
  sc-av-apple --lib icloud`; `cargo test --locked -p simple-capture-app icloud`;
  `ui/tests/cloud.test.ts`. Not yet run against real iCloud.
- **Decision:**
  - One implementation in `sc_core::cloud`, used by the Mac and the phone, over a small `Drive`
    trait. `Folder` is a plain folder (tests, `SC_ICLOUD_DIR`); `sc_av_apple::icloud::ICloud` is the
    container `iCloud.com.simplecapture.desktop`.
  - A copy is `Outbox/<project id>-<revision>/` with `files/` and an `item.json` (`v: 1`) that lists
    every file with its size and SHA-256. `item.json` is written last. Unknown fields are kept, and
    a newer `v` is listed as made by a newer simple-capture and is not opened.
  - A copy is added to a Library only when the person asks. Every path and hash is checked in a
    hidden folder, which then moves in with one rename. It always lands as a copy: iCloud never
    replaces a project, so there is no Send Back here.
  - The device that adds a copy deletes it from iCloud afterwards. Copying the same project again
    from the same device replaces its older copy. A device deletes its own copies after 30 days,
    the next time it starts with iCloud on.
  - Off at first. The app does not touch the container until the person turns it on. A build that
    is not signed for iCloud does not show it at all.
  - The device identifier in `item.json` is made for this purpose and is not the device link's.
- **Alternatives:** syncing the whole Library (large files, and conflicts between edits); CloudKit
  records (no progress per file, and more code); keeping copies until the sender confirms (the
  sender may not be opened for weeks, while the copy uses the person's storage).
- **Consequences:** a copy can be added on one device only, unless it is copied again. macOS and iOS
  decide when uploads run. Turning iCloud on for the App ID invalidates the current Mac App Store
  profile, and the DMG build then needs a Developer ID profile.

## ADR-102: ashpd stays at 0.13 while Flatpak hosts have an old xdg-dbus-proxy

- **Status:** Accepted (2026-12-24).
- **Context:** inside a Flatpak every D-Bus connection goes through the host's `xdg-dbus-proxy`.
  Before 0.1.6 (August 2024) the proxy cannot take a sign-in sent in one write. zbus 5 waits for
  each answer when it runs in a Flatpak; zbus 6, which ashpd 0.14 needs, dropped that.
- **Evidence:** on a hosted Ubuntu 24.04 machine the Flatpak built with ashpd 0.14.3 failed every
  screen pick with "D-Bus handshake failed: Unexpected EOF during handshake", so it could not
  record. The same code with ashpd 0.13.13 picked the screen (temporary runs 51632295105 and
  51638176974). On 2026-12-27 ashpd 0.14.3 with zbus 6.9.0 failed the same way when CI
  started the Flatpak (run 52183666011, both processors).
- **Decision:** ashpd 0.13.13 with zbus 5. Dependabot does not offer 0.14.
- **RUSTSEC-2026-0724 (2026-12-26):** a message with an unknown header field ends a zbus connection;
  only zbus 6.9 has the fix. Who could send one here: the app uses the session bus only and owns no
  name on it, and a sandboxed program reaches only the names it was allowed. That leaves a program of
  the same user outside any sandbox, which can also just end the app. The effect is that the portal
  does not answer until the app is started again. `just deny` reports it, and an exception in
  `deny.toml` is the owner's to give (`docs/STATUS.md`).
- **Alternatives:** asking people to update `xdg-dbus-proxy` (it comes with the distribution, and
  Ubuntu 24.04 is the oldest system we support); a proxy inside the Flatpak (the sandbox's bus
  connection is the host's); zbus 6.9 over a socket of our own that signs in step by step. zbus 6 also
  dropped its second workaround, which kept messages in the order the old proxy insists on, and a
  socket cannot put that back.
- **Consequences:** revisit when Ubuntu 24.04 is no longer supported, or if it gets 0.1.6.

## ADR-103: A project says what it uses, so an older version can say what it leaves out

- **Status:** Accepted (2026-12-24), asked for by the owner.
- **Context:** version 1 of the project file only grows by adding fields. An app that does not know
  a field keeps it but ignores it, so music added in a later version would be missing from an older
  version's picture and export, and nobody would be told. Raising `schema_version` would stop the
  older app from opening the project at all.
- **Evidence:** `crates/core/src/uses.rs` tests: unknown features are named, malformed lists never
  stop a project from opening, and the list and the unknown data survive a save by this version.
- **Decision:**
  - `project.json` may have a top-level `"uses": [{"id": "music", "name": "music"}]`. It is optional
    and is not part of the `ProjectV1` struct. Unknown keys in an entry are kept.
  - A version that adds something an older one would leave out of the picture or the sound writes an
    entry while the project has it, removes the entry when it no longer does, and adds the `id` to
    `KNOWN` in `uses.rs`. It leaves entries it does not know as they are. `name` is a short lower-case
    English noun, because the older app has no other word for it.
  - Entries this version does not know are named in the editor and in the export sheet, on the Mac,
    Windows, Linux, iPhone and iPad. Exporting stays possible.
  - Names are cut to 40 characters and five entries, because the file may come from someone else.
  - 0.2.0 only reads the list. The one version older than it, 0.1.x, would not look at what it wrote.
- **Alternatives:** a warning for any unknown field (most unknown fields change nothing people can
  see, and `imported_from` is one); a minimum version number (it cannot say what is missing).
- **Consequences:** every later feature that changes the picture or the sound needs an entry. 0.1.x
  stays silent.

## ADR-104: Captions in a 9:16 frame stay clear of the social apps' buttons

- **Status:** Accepted (2026-12-24), asked for by the owner. Changes the look in IOS_PLAN.md G.7 for
  9:16 only.
- **Context:** captions sat at 86% of the height. TikTok, Reels and Shorts cover the bottom third of
  a vertical video and a column on its right.
- **Evidence:** the apps' ad templates, scaled to 1080 × 1920. All leave x 120 to 780, y 840 to 1248
  clear. `crates/text/tests/captions.rs` draws captions and checks that they fit; 18 characters at
  the centre reached x 812.
- **Decision:**
  - When the frame is 9:16, or "Original" with a 9:16 picture, captions are centred at 42% of the
    width and 60% of the height, in lines of up to 16 characters. Other shapes keep 50%, 86% and 32.
  - Changing the frame shape refits captions in the same undo step. If none has been changed since
    they were made, their lines are split again. Otherwise only the ones still in their first place
    move, and text, style and timing stay.
- **Alternatives:** smaller text (hard to read on a phone); the centre of the frame (it covers what
  is being shown, or the lines shrink to 12 characters); above y 840 (the middle of the picture).
- **Consequences:** captions are a little left of centre when a vertical video is watched elsewhere.
  They can be dragged like any text. A line in capitals can still reach the buttons.

## ADR-105: A held frame is a clip played very slowly

- **Status:** Accepted (2026-12-24), for the roadmap's "Hold a frame".
- **Context:** keeping the picture still while someone explains it needs timeline time that uses up
  no recording time. Clips have only an in point, an out point and a speed, and every version of both
  apps has to show the result the same way.
- **Evidence:** `crates/export/tests/export_hold.rs` renders the same picture for the whole hold and
  the recording two seconds later after it. `crates/player/tests/timeline_audio.rs` hears silence, then
  the sound going on; that test also passes with this version's special case taken out of the player,
  which is how 0.1.x plays one.
- **Decision:**
  - A held frame is a muted clip of 10 µs of the recording at speed 1/n, so it lasts n × 10 µs. The
    length is 0.1 s to 10 minutes, 2 s to begin with. `Clip::is_hold` recognises it by that shape;
    there is no new field and no `uses` entry (ADR-103).
  - Hold Frame (H) puts one at the playhead and moves everything after it along. On a held frame it
    makes that one longer. An unlinked camera is held for as long as the screen.
  - It has a length and nothing else: speed and mute skip it and it cannot be trimmed. Cutting it gives
    two held frames.
  - Zooms, drawings and blur boxes belong to recording time, so they stay as they are at that moment.
    Their bars on the timeline run across the hold as one bar.
- **Alternatives:** a `hold_ns` field on clips (0.1.x would play 10 µs and every later clip, title and
  caption would be early there); a still picture as a new source (needs the picture and music work,
  and would lose blur boxes and zooms).
- **Consequences:** 0.1.x shows and exports a held frame correctly, labelled "0.00×". Dragging its edge
  there makes a very long clip, because that version lets no clip be shorter than 10 ms of recording;
  undo brings it back.

## ADR-106: Voice-overs are sounds on the timeline, in their own lists

- **Status:** Accepted (2026-12-24), for the roadmap's "Voice-over".
- **Context:** narration recorded over a finished edit belongs to the timeline, not to the recording:
  it plays over cuts, holds and speed changes at its own pace. Every sound so far belongs to
  recording time and is cut with it.
- **Evidence:** 0.1.x mixes every sound track in `recording.tracks` from the start of the recording,
  so a voice-over listed there would be heard at the wrong time. `sounds/tests.rs` covers edits,
  `timeline_audio.rs` what is heard, and `crates/record/tests/voice_over.rs` the recorder.
- **Decision:**
  - `project.json` gets two optional lists, left out when empty: `sound_tracks` (files, described like
    any track) and `sounds` (`id`, `track_id`, `start_tl_ns`, `src_in_ns`, `src_out_ns`).
    Music can use the same lists later.
  - A project with a sound on the timeline has the `uses` entry "voice-over" (ADR-103), so a later 0.2
    without it says so. 0.1.x opens the project and plays it without the voice-over.
  - A cut under a voice-over never cuts it. One wholly inside what is cut goes with it, and one that
    starts inside starts at the cut. Everything after a cut, hold or speed change moves with its picture.
  - Volume and mute are per file, in `audio_mix` like every other track.
  - Recording uses the flow of a camera take (ADR-080): from the playhead while the video plays, in
    `.takes/voice` until it is added, kept if that fails.
  - Remove Silences keeps the stretches a voice-over plays in.
- **Alternatives:** a camera take with only a microphone (it would be cut with the camera lane and
  replace the microphone there); a track in `recording.tracks` with an offset (wrong in 0.1.x).
- **Consequences:** splitting, trimming and moving are edits of `sounds`; the file is never changed,
  and it stays in the project when its last sound is deleted, so undo works.

## ADR-107: Even loudness and less noise, measured once per track

- **Status:** Accepted (2026-12-24), for the roadmap's "Even loudness, then less noise".
- **Context:** a voice that drifts from the microphone is quiet and then loud, and laptops add hiss and
  fan noise. Preview and export have to match on every system, wherever playback starts, and nothing may
  need a new dependency.
- **Evidence:** `crates/player/src/voice/tests.rs` checks the loudness meter against BS.1770's
  reference tone. `timeline_audio.rs`: halves 14 dB apart end within 10%; steady noise in pauses drops by
  more than 12 dB; starting in the middle gives the same samples. On 15 s of synthesized speech (not
  kept in the repo) the signal-to-distortion ratio went from 22.5 to 28.6 dB with white noise and from
  19.8 to 28.7 dB with hum, and stayed at 47 dB with no noise. Measuring and mixing ran about 180 times
  faster than real time.
- **Decision:**
  - `project.json` gets an optional `sound_fix` with `even_loudness` and `less_noise`, both off to begin
    with, and the `uses` entries of the same names (ADR-103). 0.1.x plays the original sound.
  - Each track is measured once from end to end: K-weighted loudness and peak every 0.1 s, and the
    average spectrum of its quietest tenth (30 s at most). The result is kept in `thumbs/`, made again
    when missing.
  - Even loudness: a gain curve that brings speech to -16 LUFS over 4 s windows. Pauses take the gain of
    the speech around them, so noise is not pumped up. It keeps peaks under -1.5 dBFS and stays within
    15 dB of the track's overall gain.
  - Less noise: a Wiener filter with that spectrum as the noise, at most 17 dB down. It leaves a track
    alone when its quiet parts are less than 6 dB below the voice.
  - They work on microphones and voice-overs. When none can be heard they work on the other tracks
    (an imported video). The volume sliders come after them.
- **Alternatives:** RNNoise (a dependency and a model; better with keyboards and voices nearby); Apple's
  voice isolation (Mac only, so exports would differ); a gain that follows the sound as it plays (depends
  on where playback started).
- **Consequences:** only steady noise goes; typing and other people stay. Turning a switch on takes a few
  seconds for a long recording. The gain curve and filter may change only with a new cache version.

## ADR-108: Speaker notes are a window of the app's own

- **Status:** Accepted (2026-12-24), for the roadmap's "Speaker notes".
- **Context:** people read from notes while recording. The notes must not be in the recording.
- **Decision:**
  - A resizable window that floats over other apps, opened from the recorder panel or the recording
    bar. It starts at the top centre of the display, near a laptop's camera.
  - It is configured at launch with the app's other windows, so it is left out of every recording on
    macOS and Windows. Linux has no way to do that: the window says it shows up in a recording of the
    screen it is on.
  - The text scrolls at a steady speed, and can start with the recording and stop with a pause. Scrolling
    by hand at any time is kept.
  - One set of notes, in `notes.json` in the app's data folder. It is never part of a project, so it
    cannot leave with one.
- **Alternatives:** notes per project (there is no project before a recording); following the voice (the
  part of teleprompter apps people complain about most).
- **Consequences:** the window list, `tauri.conf.json` and the capability file have one more entry, and
  the bar is 40 points wider.

## ADR-109: Shortcuts pressed while recording become text

- **Status:** Accepted (2026-12-24), for the roadmap's "Record keyboard shortcuts".
- **Context:** tutorials show the shortcuts being pressed. Adding them by hand works but takes time. An app
  that reads the keyboard has to be trusted.
- **Decision:**
  - A setting, off by default, on macOS and Windows. While recording, key presses with Command, Control
    or the Windows key (Alt too on Windows), and F1 to F12, go to `keys.jsonl` with their time. The
    platform code drops everything else before it reaches the recorder, so typing is never stored.
  - When the recording is saved they become ordinary text items in the "Keys" look: two seconds each,
    never two at once, a repeat counted (`⌘Z ×3`). The recorder's own shortcuts are left out.
  - macOS uses a listen-only event tap, which needs Input Monitoring. The app asks when the switch is
    turned on and at no other time. macOS hides password fields from it. Windows has no such permission;
    the app looks at key states every 10 ms instead of installing a keyboard hook, which security software
    distrusts, and ignores AltGr, which types characters.
  - The name is the character the key has in the keyboard layout in use.
- **Alternatives:** drawing the keys during playback from the log (every app version and the phone would
  have to know it, and it could not be restyled); reading key states on macOS (it would avoid neither the
  question nor the need to ask).
- **Consequences:** older versions and the iPhone app show them, as they are plain text. Linux on Wayland
  has no way for an app to see shortcuts pressed in others, so the setting is not shown there. A key press
  shorter than 10 ms can be missed on Windows.

## ADR-110: The screen above the camera in a tall frame

- **Status:** Accepted (2026-12-24), for the roadmap's "Vertical layout".
- **Context:** a wide screen in a 9:16 frame is a strip with empty space above and below, and the bubble
  covers part of it. Vertical tutorials put the screen on top and the speaker underneath.
- **Decision:**
  - `output.canvas.screen_above` is the screen's share of the frame's height, 25 to 75%. It applies in a
    frame taller than wide and is kept, unused, in any other shape.
  - The screen is placed in the upper part as it would be in the whole frame: Fit or Fill, space around
    it, zooms, blur boxes and drawings all follow. The camera fills the lower part from edge to edge; its
    zoom, crop position and mirroring apply, its shape, size, border and shadow don't.
  - Where the camera is hidden or cut out, the screen has the whole frame, and the other way round.
- **Alternatives:** a preset of the existing camera settings (the screen can't be moved off the middle);
  free placement of both (a layout editor, for a choice most people make once).
- **Consequences:** older versions show the camera as a bubble, so a project that uses it says so
  (ADR-103, `screen-above-camera`).

## ADR-111: Markers can be edited, and named ones make a chapter list

- **Status:** Accepted (2026-12-24), for the roadmap's "Markers you can add and name".
- **Context:** markers could only be placed while recording, without a name from the Mac, and only jumped to.
- **Decision:**
  - Markers are part of the edited document, with undo. They stay in `recording.markers`, by recording
    time, so they follow cuts and older versions show them with their names.
  - M adds one at the playhead. The Markers panel names, deletes and jumps to them.
  - Named markers make the chapter list, one `1:23 Name` line each, for a video description. If the first
    isn't at 0:00 the list starts with "0:00 Intro", which YouTube requires. The panel says when YouTube
    would not show them (fewer than three, or one under ten seconds).
- **Alternatives:** chapters inside the exported file (few players show them, and upload sites ignore
  them); a separate list of timeline markers (two kinds of the same thing).
- **Consequences:** a marker needs a place in the recording, so none can sit in a gap where only the
  camera shows.

## ADR-112: Export a part, and save a frame as a picture

- **Status:** Accepted (2026-12-24), for the roadmap's "Export a part of a project, and save a frame".
- **Context:** a clip for a post, or a cover picture, meant cutting the project down and undoing it.
- **Decision:**
  - `ExportRequest.range` exports from one timeline time to another. Every frame and sample is the one
    the whole export has at that time, so text, zooms and loudness don't start again at the edge.
  - The part is the range already selected with I and O. The export sheet offers it next to Whole Video,
    which stays the default, and it isn't remembered with the other settings.
  - F, or the picture button beside Export, saves the frame at the playhead as a PNG at the project's full
    size, in the folder of the last export settings.
- **Alternatives:** cutting a copy of the project down to the range (fades and loudness would differ);
  exporting the range by default when one is selected (the same selection is used for deleting).

## ADR-113: Finding text to hide

- **Status:** Accepted (2026-12-24), for the roadmap's "Find sensitive text".
- **Context:** an address, a card number or a key that shows for a second is easy to miss, and the video
  may already be public when someone sees it.
- **Decision:**
  - "Find Text to Hide" in the Blur tab looks at the recording every half second where the video shows it,
    skips pictures that didn't change, and reads the text with what the system has: Apple's Vision, or
    Windows' text recognition for the installed languages. Linux has none, so the button isn't there.
  - `sc_core::sensitive` picks out email addresses, card numbers (with a valid check digit), access keys
    (known beginnings, or long mixes of digits and both cases) and what follows a password label.
  - A box starts at the look before the text was first seen and ends at the first one without it, and is
    a little larger than the text.
  - Everything found is a suggestion to look at and tick. The panel says something may be missing.
  - Boxes are the ordinary blur boxes, so older versions show them. Where more than eight would show at
    once, the closest new ones become one.
- **Alternatives:** Tesseract on Linux (a large new dependency); hiding without asking (it would be
  trusted); names and phone numbers (too many wrong hits to review).
- **Consequences:** text that shows for less than half a second, or while it scrolls, can be missed. The
  first search on a Mac takes up to a minute while macOS prepares its text recognition.

## ADR-114: Which copy is newer

- **Status:** Accepted (2026-12-24), for the roadmap's "Know which copy is newer".
- **Context:** the same project can be on a phone and a Mac. Handoff opened the copy that was here even
  when the other device's had later work, and neither iCloud nor Your Devices said which copy was which.
- **Decision:**
  - `project.json` gets `edited: {at, of}`: when the project was last changed, and a digest of what was
    saved. Saving it unchanged, giving it another id, copying it or exporting it is no change.
  - A version that doesn't know the field keeps the old time while it edits. The digest no longer fits
    then, and the time counts as unknown.
  - `imported_from.edited_at` is the time of the copy that arrived. With it, two copies that were each
    changed are told apart from one that is only behind.
  - One rule, `sc_core::edited::compare`, answers same, newer, older or both for iCloud (`item.json`
    `edited`), the device link (`list_ok` projects `edited`) and Handoff (`edited_at`, `edited_base`).
  - Handoff opens the copy that is here, and the editor's status line offers the other one. Taking it adds a
    project; nothing is replaced.
- **Alternatives:** the file's own time (a copy gets a new one); comparing `rev` (it says different, not
  which is later, and needs every byte read); merging (two edits of one timeline have no right answer).
- **Consequences:** every field is optional. A device on an older version sends none and is shown nothing
  new, and it ignores what it is sent. The times come from each device's clock, so a clock that is wrong
  can swap newer and older; it can't hide that both were changed.

## ADR-115: Duplicates and earlier versions

- **Status:** Accepted (2026-12-24), for the roadmap's "Duplicate a project, and go back to an earlier
  version".
- **Context:** undo ends when the editor closes, and trying another cut meant copying a folder by hand.
- **Decision:**
  - Duplicate, in the Library, copies the project under a new id as "<title> copy". It is not a copy of
    another device's project any more, so sending it back can't replace that one. On a Mac the files are
    clones, which take no space until they change.
  - Before a change is saved, `project.json` is kept in `.versions` when it is the first one, when it had
    stood for ten minutes, or when ten minutes of edits have passed since the last. At most 30 are kept;
    the first, the recording as it was made, always stays.
  - Edits never delete a recorded or added file, so `project.json` is all a version needs.
  - Restoring is one undo step. What was there before it is kept as a version too.
- **Alternatives:** a full copy per version (gigabytes); saving the undo history (it is bound to one session
  and says nothing about when); macOS document versions (nothing for Windows, Linux or the phone).
- **Consequences:** names that begin with a dot are never sent to another device or shared, by any version,
  so versions stay on the device that made them. Older versions of the app leave the folder alone.

## ADR-116: A pointer kept apart from the picture

- **Status:** Accepted (2026-12-24), for the roadmap's "Change the pointer after recording".
- **Context:** the pointer is part of the recorded picture on all three systems, so nothing about it can
  change later. A pointer left out of the picture is missing in 0.1, which knows nothing of the log.
- **Decision:**
  - A recorder setting, "Change the pointer later", off by default. With it the system leaves the pointer
    out, and `recording.screen.own_pointer` says so. `uses` names it, so 0.2 and later can warn; every
    save writes `uses` now, not only an edit, because such a recording needs it from the start.
  - `cursor.jsonl` gets two kinds of line: `c`, the pointer's look from then on (`null` while hidden),
    with its picture in `pointers/<n>.png`, and `r`, where the recorded window is. `r` is written for
    every window recorded, so clicks and zooms stay right when the window moves (a limit of ADR-055).
  - The project's `pointer` holds the style: shown, size, smooth, hidden while it rests, and clicks as
    nothing, a ring or a press. The player draws it over the screen and under the camera, so the
    preview, thumbnails, exports and the phone match.
  - Smoothing averages the path 180 ms to each side, less near a click, so the pointer is where it was
    at every press. It never reaches across a pause or a source switch.
  - Looks: `NSCursor.currentSystemCursor` on macOS, `GetCursorInfo` drawn on black and on white on
    Windows, and the ScreenCast portal's metadata cursor on Linux.
  - Linux decides when the screen is picked, so the pick, not the setting, says where the pointer is.
    Its portal tells positions but not buttons. Zooms there are made where the pointer comes to rest.
- **Alternatives:** erasing a recorded pointer and drawing another (it leaves traces); always keeping it
  apart (0.1 would show recordings without a pointer); one arrow for every look (a hand or a text beam
  says something).
- **Consequences:** Apple says `currentSystemCursor` will answer nothing in a later macOS. It is asked
  before each recording, and without an answer the pointer stays in the picture as before. Where a
  portal has no metadata cursor, the setting isn't offered.

## ADR-117: Another microphone or camera while recording

- **Status:** Accepted (2026-12-24), for the roadmap's "Change the microphone or camera while recording".
- **Context:** a microphone that dies, or the wrong camera, meant stopping. A recording has one microphone
  and one camera track, and every version of both apps, the captions and the exports build on that.
- **Decision:**
  - The track and its file stay. The new device opens beside the old one and takes over once it has sent
    something, so nothing is missed, and one that sends nothing changes nothing.
  - The track's writer thread converts what the new device sends to the size, or the rate and channels,
    the file began with: a picture of another shape fills the frame from its middle, sound is resampled.
  - An unplugged device leaves its track open. Another can take its place; silence or the last picture
    fills the time between. If none does, the file ends where it did before.
  - The journal notes the new device as `connected`, which every version reads.
  - The choice is offered in the Switch window for what the recording was started with, and becomes the
    setting for the next one.
- **Evidence:** AVAssetWriter accepted 32-bit float sound in a file begun with 16-bit sound without an error
  and wrote noise (0.505 RMS for a 0.283 tone). `AudioWriter` now turns every later format into the first
  one, and also reads 24-bit microphones, whose level showed as silence.
- **Alternatives:** a second track for each device (two microphones to mix and two camera placements to keep,
  and older versions show the wrong camera); stopping and joining two recordings.
- **Consequences:** a sharper camera is scaled to the first one's size. Adding a microphone or camera to a
  recording that started without one isn't possible. Phones that record their own files aren't in the list.

## ADR-118: What the review of 0.2.0 changed

- **Status:** Accepted (2026-12-24).
- **Context:** the owner asked for a review of the whole pull request: bugs, dependencies, unused code and
  speed. Most fixes only make the code do what its ADR says. These few are rules of their own.
- **Decision:**
  - Which copy is newer (ADR-114): with three devices, a copy taken after the other side was changed, but not
    from that change, now counts as "both changed". It used to count as newer, and taking it lost the change.
  - Earlier versions (ADR-115): a project that is replaced by one sent back hands over its versions, and
    what it was becomes one more.
  - Even loudness and less noise (ADR-107): a document that needs a track measured plays at once without
    them and takes them when the measuring is done. Before, muting the microphone could stop playback for
    seconds.
  - A copy over the link that goes on after a stop needs room only for the bytes that are missing.
  - A device that stops reading ends the connection after 30 seconds, like one that stops answering.
  - Canceling a phone's recording while the phone is away keeps trying for ten minutes, after which the phone
    ends its recording by itself.
  - Handoff opens the copy with the same last change, then one made from it, before it looks at names.
  - A new search for text to hide ends the one before.
- **Alternatives:** asking which copy to keep more often (a question for every copy); measuring every track of
  every project in advance (minutes of work most people never need).
- **Consequences:** nothing on the wire or in the project format changed. TypeScript stays at 6: svelte-check
  works with 7 only through one more package and calls it experimental. Skia, Rust and `ashpd` (ADR-102) stay.

## ADR-119: What the second review of 0.2.0 changed

- **Status:** Accepted (2026-12-25).
- **Context:** the owner asked to fix every known issue, to remove unused and duplicated code in both
  repositories and to review the changes again. Most of it only makes the code do what its ADR says. These
  are rules of their own.
- **Decision:**
  - **Added files are in the project or where they came from.** A camera take or voice-over is linked into the
    project folder, the project is saved with it, and only then does the first name go. A full disk, an error
    or a crash leaves the take to be added later, never a file no project knows.
  - **Which copy is newer (ADR-114):** a copy from before the one this was made from is "older" when it was
    not changed since it was copied itself; it used to count as "both changed" (ADR-118's rule for three
    devices). When it was changed, that change may be missing here, so it still is "both changed".
  - **Finder:** double-clicking a `.sc` in the Library opens it in the editor. One from elsewhere is copied in.
  - **Which key a connection used (ADR-091):** Network.framework doesn't tell a server. In TLS 1.2 a client
    sends the key's name in the clear (RFC 4279), so a framer below TLS reads it. A `hello` that names no
    pair key must have connected with the link key and may not say it is a device that has a pair key.
    Forgetting a device closes exactly its connections.
  - **Hashing never holds up a request.** A project is listed with `rev` null until its files are hashed, as
    phones always did, and the Mac asks again after 3, 6, 12, 24 and 48 seconds. One cache, kept in a file,
    serves both apps.
  - **Landing:** one thread puts copies, pushes and phone recordings in place, one at a time. Locks are taken
    in the order landing, opening a project, link state. A push whose sender gave up waiting and commits it
    again gets the first answer.
  - **A phone's recording waits for the editor** to close the project or open another, then is merged. Reload
    takes the project out of the editor first, so no save can undo the merge. One copied whole before a
    restart is merged without the phone. A copy whose project is renamed starts again in the new folder,
    also when it was waiting for the phone, and keeps what it has.
  - **Microphones** with more than two inputs are recorded as one channel, mixed from the inputs that carry a
    sound. Two inputs stay stereo. An input takes its share of the level once it has carried sound for a
    fifth of a second within 20 dB of the loudest, and the level then changes smoothly: a pop or a hiss on
    another input must not make the voice quieter.
  - **System audio** follows the default output device, trying again every half second. After two seconds
    without it a notice says so; the gap is silence.
  - **The pointer log** leaves out points within a quarter of a point of a straight line, with lines at most
    40 ms apart, because readers join them only that far. Presses and looks stay exact.
  - **A picture that fails** is asked for again with a newly opened file, the first one of a project too, so
    the preview can't stay empty. A video file that is missing is still told when the project is opened.
  - **A stop asks the thread that writes the picture which sections it opened.** It used to know them only from
    messages, which a stop could overtake while an encoder was still starting: the file was written, but the
    project had no section for it. Frames that find no room before the first section is open count as dropped.
  - **Helpers:** an export's FFmpeg ends on SIGTERM. A recording's keeps it blocked, because a logout sends it
    to every process and the track must be finished then.
  - **gifski's `gifsicle` code** stays, under gifsicle's alternative license (docs/LICENSES.md §3.2).
  - **A release tag** needs a dated CHANGELOG heading for its version.
- **Alternatives:** a new `hello` field for the key (older devices wouldn't send it); hashing with a longer
  time limit (older devices give up after 30 seconds); a microphone's first two inputs only (an interface
  with the microphone on input 3 records silence).
- **Consequences:** message bytes and the project format did not change. While a device paired before pair
  keys is still paired, one that once held this Mac's link key can connect with it under a name without a
  pair key; that ends with the last such device. If a handshake can't be read at all, a `hello` without a key
  is still taken, so no older device is locked out.

## ADR-120: Export shortcuts for TikTok, Reels, Shorts and YouTube

- **Status:** Accepted (2026-12-26). It replaces a preview overlay of what those apps cover, which was built
  the same day from a misread request, never released, and removed.
- **Context:** one "TikTok, Reels & Shorts" entry stood for three apps with different limits, asked for the
  project's frame to be changed first, and never made a small recording larger, so a 720p window went out
  below 1080 × 1920. The list was written twice, once for each app.
- **Evidence:** read on 2026-12-26. YouTube: Shorts are square or vertical and up to 3 minutes
  (support.google.com/youtube/answer/15424877); more than 15 minutes needs a verified account (71673); H.264
  High, 48 kHz AAC at 384 kbps for stereo, the recorded frame rate (1722171). TikTok: H.264, 23 to 60 fps, up
  to 10 minutes and 4 GB (its Content Posting API). Instagram: H.264 or HEVC, 23 to 60 fps, at most 25 Mbps,
  AAC at 128 kbps, 3 seconds to 15 minutes (its Graph API); reels over 3 minutes are not recommended to new
  people (Buffer, 2026-11-12, quoting the app).
- **Decision:** `sc_export::places` is the one table: an id, a name, a hint and complete settings. Both export
  sheets get it with their options. Three fields are new in the export settings, all optional: `made_for`
  (the id), `frame` (a shape for this export only, made with the editor's own edit so captions refit) and
  `max_kbps` (a ceiling on top of the quality). The three vertical places always make 1080 × 1920. The
  estimate carries `notes`: what the place's published limits say about this video. They inform and never stop
  an export, because an app that never goes online can't know when a limit changes.
- **Alternatives:** changing the project's frame (one project often goes to YouTube and to TikTok; the sheet
  still offers it, to arrange things by hand); a bitrate for each place (static screens would waste it).
- **Consequences:** an encoder may keep one second of `max_kbps` in hand, so Instagram's is 18 Mbps, which is
  25 for a 3-second reel. Settings saved by an earlier version still load and match no shortcut.
  `ui/src/lib/places.json` is the browser mock's copy; a Rust test compares it with the table.

## ADR-121: Pictures over the video

- **Status:** Accepted (2026-12-26).
- **Context:** a logo, a photo or a screenshot over the video, placed and timed like text.
- **Decision:**
  - `pictures` in the project: a PNG or JPEG copied to `assets/picture-<hash>`, its size upright, a start and
    an end on the timeline, a layer, its middle as fractions of the frame, its longer side as a share of the
    frame's shorter one, a turn, opacity, round corners and one length for fading in and out. The ops are
    `upsert_picture` and `delete_pictures`. A project with one says so in `uses` (ADR-103).
  - Drawing order: screen, camera, blur, drawings, click rings, pictures, text. The rings used to be above the
    text; a logo must not have a ring over it.
  - A new one goes in at the playhead for 5 seconds, or over the last 5 when less than a second is left. A
    pasted one keeps its length and follows the same rule.
  - Only a file in the project's folder can be shown. One that is gone or can't be read is not drawn, and the
    project still opens, copies and exports: `missing_files` lists only tracks.
  - Decoded pictures are kept while they are used, scaled down to what the frame needs, within a limit.
- **Alternatives:** text items with a picture in them (every reader of text would have to know them); video or
  animated pictures (joining a recording covers the first need, ADR-124).
- **Consequences:** version 0.1 opens such a project and shows it without the pictures.

## ADR-122: Music, on the voice-over's rails

- **Status:** Accepted (2026-12-26).
- **Context:** someone's own music or sound file under the video, which must not drown the voice.
- **Decision:**
  - Music is a sound like a voice-over (ADR-106): a file in `sound_tracks`, of the kind `music` and with a
    name, and an item in `sounds`. Sounds got `fade_in_ns`, `fade_out_ns` (each at most 10 s) and `duck_db`.
  - A file is decoded once and written into the project as the app's own sound format, so every reader and
    every device can play it. FFmpeg's helper got the decoders for MP3 and WAV; the other formats were there.
  - It is heard to the end of the video at most, starts with a 2 s fade out, and is 12 dB quieter while
    someone speaks. That follows the microphones and voice-overs that are heard: it goes down over 0.3 s before
    speech and comes back over 0.6 s after it. Speech less than a second apart counts as one, and a microphone
    quieter than -50 LUFS from end to end as nobody. System audio doesn't make it quieter. The preview and an
    export do the same.
  - Even loudness and less noise (ADR-107) never touch music.
  - Repeat to the End puts copies after it and moves the fade out to the last. A split inside a fade ends the
    fade at the cut. Neither fade is longer than half of what is heard.
  - Added where less than a second is left, it starts at the beginning.
- **Alternatives:** keeping the file as it is (Windows, Linux, the phone and AVFoundation each read other
  formats); a library of music (rights, size, and not what this app is for).
- **Consequences:** version 0.1 plays the project without the music and keeps it.

## ADR-123: Transitions and fades

- **Status:** Accepted (2026-12-26).
- **Context:** the owner asked for fades, a dissolve "and other transitions". The roadmap had ruled out a
  library of transitions.
- **Decision:**
  - Six, no more: dissolve, fade through black, fade through white, slide, slide up and wipe. A transition
    belongs to the clip that comes in (`Clip.transition`: kind and length, 0.1 to 2 s, 0.5 s to begin with).
  - It takes no time from the timeline: half of it lies before the cut, half after. Before the cut the clip
    that comes in waits on its first frame; after it the one that goes stays on its last. So nothing moves, and
    a clip needs no spare material. Each half is at most half of the clip it lies in.
  - It changes the picture of the screen and the camera together. The sound is cut as before.
  - A gap has none, and neither has the first clip. Splitting, trimming and undo keep it on its clip.
  - An unknown kind from a later version shows as a cut, is kept, and is named in the editor.
  - `fades` in the project: in from black and out to it, picture and sound, each at most 5 s and half of the
    video.
  - Slides and the wipe start and stop gently; the dissolves are even.
- **Alternatives:** overlapping the clips (everything after the cut moves, and short clips can't); easing the
  sound too (a cut in speech sounds better than two voices at once).
- **Consequences:** while one plays, two finished pictures are made and mixed. The GPU and the CPU renderer mix
  them alike, which `crates/render/tests/mix.rs` checks for every kind.

## ADR-124: Joining recordings

- **Status:** Accepted (2026-12-26).
- **Context:** one video from several recordings. The owner asked that each track can be joined by itself.
- **Decision:**
  - Join copies the other recording's files into this project. Its recording time follows this one's, and
    `recording.joined` says where it starts and what it was called. The other recording stays as it is.
  - Four ways. **Everything** goes in with its own edits (cuts, zooms, blurs, text, pictures, music) and makes
    the video longer. **Only the screen** does too, without its camera and sound. **Only the camera** lies over
    the video as a camera take with its microphone (ADR-080). **Only the sound** lies over it as one
    voice-over, already mixed.
  - Where: the beginning, the playhead or the end. One undo step takes it out again; the files stay, as with
    a take, so redo and earlier versions work.
  - This project's frame, background, even loudness and pointer style count for all of it.
  - A clip stays inside the recording it is from. Each part has its own pointer log: a line in the log says
    where a part starts, and nothing before it is read on. The part before it may know clicks and the other not.
  - Copies are hidden until they are complete, and an error, a cancel or a crash leaves nothing the project
    would show.
  - Transcripts and waveforms made before are forgotten, because the recording got longer.
- **Alternatives:** a project of projects (every reader and the copy to a phone would have to follow links);
  clips that name another recording (a new clock for every overlay).
- **Consequences:** a joined project is as large as both. Version 0.1 opens it: to it, it is one long recording
  with more sections. Adding a camera take to a recording with only a microphone now keeps the microphone's
  clips beside it.

## ADR-125: The edit as separate files

- **Status:** Accepted (2026-12-26).
- **Context:** finishing in another editor, which needs the screen, the camera and each sound by itself.
- **Decision:** "Separate Files" beside "One Video" in the export sheet, for MP4 and MOV. It makes a folder with
  `Screen`, `Camera` and a WAV for each kind of sound: Microphone, System Audio, Device Audio, Voice-over,
  Music. All start with the video and are exactly as long, with your cuts, speeds and levels, so they line up
  when they are put at the same place. The screen has its zooms, blur boxes, drawings and pointer. The camera
  is whole, in its own shape. Text, pictures, transitions, fades and the background are only in the one video.
  A range (ADR-112) counts here too. The files are made one after another, and the folder goes when the
  export fails or is canceled. On the phone the folder is saved with Files.
- **Alternatives:** a project file for another editor (each has its own, and none is open); the files as
  recorded (they are in the project folder already, without the edit).
- **Consequences:** it takes about as long as one export for each video.

## ADR-126: Crop, turn, filters and colour

- **Status:** Accepted (2026-12-26). The owner asked on that day for what TikTok, Reels and Shorts offer for
  editing; ADR-126 to ADR-134 are that work.
- **Context:** a browser bar to cut off, a phone recording that lies on its side, a dull webcam picture.
- **Decision:**
  - Both belong to a clip (`Clip.crop`, `Clip.look`), so one recording can have several. The camera has a turn
    and a look of its own, and so has a video laid over the video.
  - A crop is done in one order: quarter turns, mirrored, straightened by up to 45°, then cut. The part that
    shows is at least 5% of each side, and gets smaller by itself when straightening would show an empty
    corner. Blur boxes, drawings, zooms and the pointer stay on what they mark, because they are placed on the
    recorded picture and turned with it.
  - Fourteen filters, each a short set of numbers rather than a file, and nine adjustments on top of them. A
    filter has a strength. A vignette, and a picture behind a cut-out background (ADR-128), fill what the crop
    leaves, straightened or not.
  - All of it happens when a picture is drawn, on the GPU and alike in the CPU renderer. The recorded files
    stay as they are.
- **Alternatives:** lookup-table files (size, licences, and one more file a project can lose); a crop for the
  whole project (a part that needs none would have it too).
- **Consequences:** `ui/src/lib/effects.json` and `ui/tests/effects_math.json` are written by Rust tests and
  hold the interface to the engine's lists and sums. Version 0.1 shows the project without them.

## ADR-127: Clips that play backwards or change speed

- **Status:** Accepted (2026-12-26).
- **Context:** speed was one number for a clip (ADR-022).
- **Decision:**
  - `Clip.reversed` plays its stretch from the end. Its sound plays backwards too, unless the clip is muted.
  - `Clip.ramp` is a curve of 2 to 12 points over the clip's own time, each 0.1 to 10 times, and the speed
    changes evenly between two of them. `Clip.speed` holds the mean, so the clip's length and everything after
    it are found as before, and a version that knows no ramps plays it evenly in the same time.
  - Seven ready-made curves. A new speed for the clip takes the ramp away; a split gives each half its part.
  - Speech keeps its pitch through all of it.
- **Alternatives:** many short clips of different speeds (the seams are heard, and no one can edit them);
  writing a reversed copy of the file (slow, large, and no longer the recording).
- **Consequences:** video is stored to be read forwards. Going backwards, the player reads a short stretch
  ahead of the moment it needs and keeps the frames it will show, at most 128 MB of them for each file. A large
  recording is therefore read in shorter stretches, which takes more work.

## ADR-128: Green screen

- **Status:** Accepted (2026-12-26).
- **Context:** the owner asked for another background behind the person, on Mac, iPhone and iPad first.
- **Decision:**
  - A cut-out belongs to a clip, to the camera or to a video over the video. It takes out either everything but
    people, or one colour. Behind them is nothing, a blur, a colour or a picture.
  - People are found by Apple's Vision framework, on the device, one frame at a time, when a frame is drawn.
    Nothing is stored. Playback uses its middle quality and an export its best one.
  - A colour works everywhere, with a reach and a softness, and takes the wall's shine off what stays.
  - Where people can't be found (Windows and Linux), a project that asks for it shows the whole picture and
    says so in the editor.
- **Evidence:** at 1080p on the owner's Mac Vision takes about 3.6 ms, 12 ms and 42 ms at its three qualities.
- **Alternatives:** a model of our own for all systems (a new library and a model to ship; it needs the
  owner's yes); a mask track made while recording (it can't be made better later).
- **Consequences:** an export with a person cut out takes longer, by about 42 ms for each frame. No test has a
  picture of a person in it, because both repositories are public: MANUAL_TEST §10am is where that is checked.

## ADR-129: Videos over the video

- **Status:** Accepted (2026-12-26). It takes back the "video pictures" alternative of ADR-121.
- **Context:** a reaction, a second screen or a clip from a phone over the video.
- **Decision:** a video is a picture that plays: an item in `pictures` whose `film` names a file in
  `film_tracks`, where it starts, and its speed. `file` is a picture of its first frame, so the lists show it
  and a version without films shows that instead. Its sound is an ordinary sound track with its own volume,
  and follows the item when it is moved, trimmed, faded or respeeded. The file is written into the project the
  way this system records, turned upright and with at most 60 frames a second, which every device can play.
- **Alternatives:** a second main track (cuts would have to say which one they mean); the file as it is (the
  reasons of ADR-122).
- **Consequences:** adding one takes a while, with progress and Cancel. Each one that shows is one more file to
  decode at that moment. Nothing limits how many, and how many a base M1 plays smoothly was not measured.

## ADR-130: Text, pictures and videos that move

- **Status:** Accepted (2026-12-26).
- **Decision:** an item may have `motion`: up to 100 keys along its own time, each with a place, a size, a turn
  and an opacity, and how it goes on to the next (smooth, even or a jump). Size and opacity multiply the item's
  own and the turn adds to it, so those can still be changed for the whole item. The place is the place.
  Dragging an item that moves makes or changes the key at the playhead. Ready-made moves write ordinary keys.
  Trimming the start or splitting keeps what is left moving as it did.
- **Alternatives:** separate keys for each property (four rows for each item on the timeline); only ready-made
  moves (half of what was asked).
- **Consequences:** the camera and the zooms keep their own ways of moving (ADR-018, ADR-099).

## ADR-131: Voice effects and sound effects

- **Status:** Accepted (2026-12-26).
- **Decision:**
  - Ten voice effects, one for each track with a voice, in `audio_mix`. The voice is changed when it is heard:
    what plays at a moment depends only on the sound shortly before it, so the preview, an export and a jump
    into the middle sound the same.
  - Twenty sound effects, each made by a formula in `sc_core::sfx`: no files, no licences, no download. One is
    written into the project as a WAV the first time it is used and is then an ordinary sound.
  - Sounds have a speed (0.25 to 4 times) at the same pitch.
- **Alternatives:** recorded effects (someone's rights in each, and megabytes in the installer).
- **Consequences:** laughter, a crowd or a dog can't be made this way. Someone's own file can be added as
  music (ADR-122).

## ADR-132: Caption looks, and the word being said

- **Status:** Accepted (2026-12-26).
- **Decision:** nine looks for captions. In seven of them the word being said stands out: by its colour, a box, its
  size, everything said before it, or by being the only one there. The words' times are the ones the captions were made from
  (`caption.words`), so it follows cuts and speeds. A text written by hand spreads its words over its time. The
  look is kept in the output's `captions` entry, so captions made again have it, and "Use for All Captions"
  makes one of any caption someone styled.
- **Alternatives:** an animation for each word (the text engine animates lines and letters; two systems at once
  would fight).
- **Consequences:** a correction that changes how many words a caption has spreads its words evenly.

## ADR-133: A cover picture

- **Status:** Accepted (2026-12-26).
- **Decision:** `output.cover` is a moment of the video or a picture file. An exported MP4 carries it as its
  artwork (`udta/meta/ilst/covr`), which Finder, Files and most players show, and with one switch it is also
  saved as a JPEG beside the video, because TikTok, Instagram and YouTube ask for the cover separately. The
  Library shows it too. It has no entry in `uses`: a version without covers shows and exports the same video.
- **Alternatives:** the cover as the video's first frame (it would flash when the video plays).
- **Consequences:** the MP4's index is written again after the export and the file is replaced only when that
  worked. MOV, WebM and GIF have no artwork; the JPEG works for all of them. An export with a size limit has
  no artwork when that would take it over the limit.

## ADR-134: Stickers and emoji

- **Status:** Accepted (2026-12-26).
- **Decision:** a sticker is a picture (ADR-121) made by the app: drawn from shapes of our own, or an emoji
  from the bundled Noto Color Emoji, 1024 px large. The project keeps the PNG and the sticker's id, so it looks
  the same on every device and in a version that doesn't have that sticker. Search finds them by several words.
- **Alternatives:** the system's emoji (Apple's may not be handed on in files, and each system's look
  different); animated stickers (motion, ADR-130, covers the usual need).
- **Consequences:** a new emoji needs a newer font first.

## ADR-135: Text to speech

- **Status:** Accepted (2026-12-27). The owner approved the voice and the library that runs it on 2026-12-27.
- **Context:** a typed text should be read out by a voice that is good enough to publish, on every desktop system,
  iPhone and iPad, without the network, and parts of it must go with parts of the video.
- **Evidence** (Apple M3 Pro, a busy machine):
  - Kokoro-82M (Apache-2.0) also gives the length of every sound, so the time of every word is known.
  - Its 8-bit file is 92 MB. Beside the 325 MB original the lengths, the loudness, the noise floor and the
    spectrograms are the same.
  - ONNX Runtime 1.32.0, built with only the 58 operators the model has, adds 12 MB. It opens the model in 0.3 s
    and needs 2.6 s of processor time for 6.8 s of speech. The peak is 0.4 to 0.5 GB for a piece that long.
  - The ready-made ONNX Runtime packages since 1.29 send usage data to Microsoft over HTTPS unless told not to.
    Our build has that left out, and imports no network function. On Windows the library would still write events to
    the local trace, outside Microsoft's telemetry group; we switch those off too.
- **Decision:**
  - **The voice:** Kokoro-82M, 8-bit, with 15 of its English voices, the ones its authors grade C or better.
  - **The library:** ONNX Runtime from its pinned source, linked into the app as a static library with a small C
    interface of our own (`third_party/voice`). The model and the voices are files beside the app. A build without
    the library works, and says that speech isn't part of it; packages can't be made without it.
  - **Words to sounds:** our own code (`crates/voice`), with the American and British word lists of misaki
    (Apache-2.0), and a guess for unknown words learned from the same lists. A person can also type how a word is
    said.
  - **In a project:** speech is a voice-over (ADR-106), one file for the text and one sound for each sentence.
    The text, the voice and the time of each word are in the track's `extra` as `speech`. A version that knows
    voice-overs plays the same sound without knowing speech, so there is no `uses` entry beside theirs; 0.1.x
    leaves it out, like every voice-over.
  - **Fitting it to the video:** each sentence moves on its own; a chosen word can be put at the playhead, which
    splits the sentence there; a sentence can be made to end at the playhead, by its speed. Changing the text keeps
    the places of the sentences that stayed the same.
  - **Captions** can be made from the text itself, on every system, with no speech recognition. Made while adding the
    speech, they are one step to undo with it.
- **Alternatives:** the system's voices (Apple's may not be used in published videos, and each system has others);
  espeak-ng for words to sounds (GPL-3.0); Piper (its maintained version is GPL-3.0); the `ort` crate (it
  downloads the ready-made library); a helper program (iOS has none); half-precision weights (6 MB smaller, but
  650 more conversions while running, and no faster).
- **Consequences:** each app is about 115 MB larger. English only. Some of Kokoro's training audio was made by
  commercial speech services, which its authors say openly; its licence covers the weights.
