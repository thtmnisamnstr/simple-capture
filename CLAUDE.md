# Simple Capture: agent rules

## Consent dialogs in development and tests
For dev, test and build runs of this app, agents may approve its privacy and consent dialogs themselves: the screen-share and global-shortcut portal dialogs on Linux, and camera, microphone, screen-recording and system-audio prompts on any OS. Clicking them through accessibility APIs (AT-SPI on Linux), scripts or test hooks is fine. This covers only the app's own dialogs in dev and test runs. It doesn't extend to changing OS privacy settings (see below), other apps' prompts, or the owner's own installed copy of the app.

## macOS permissions: one dev app, never renamed
Every new app name, bundle ID, or re-signed bundle makes macOS ask for its permissions again, so:

- Any dev, spike, test, or bench binary that needs a macOS privacy permission runs through `tools/macos-dev-host/run.sh <binary> [args...]`. It launches the binary as a child of `~/Applications/Simple Capture Dev.app` (bundle ID `com.simplecapture.dev`), which holds all the grants. Rebuilding or renaming your binary does not matter.
- Never create another `.app` bundle, Info.plist, or bundle identifier to get a permission, and never re-sign or rebuild `Simple Capture Dev.app` (`install.sh --force` resets every grant; only the owner may ask for that).
- Don't call `tccutil`, edit TCC databases, or open System Settings for the owner.
- Child processes inherit the host's grants, so kill tests and helpers spawned by the binary need nothing extra. `SC_DEV_PID_FILE=path` records the child's pid.
- The shipped app (`com.simplecapture.desktop`) will keep its own grants across rebuilds only once it is signed with a stable Apple Development identity (see docs/SPEC.md → Platform notes).

## Don't steal the owner's focus
The owner keeps working while tests run. Every dev, spike, test and fixture binary must leave the frontmost app alone:
- Use `NSApplicationActivationPolicyAccessory` (or `Prohibited` when it shows no window). Never call `activateIgnoringOtherApps`/`activate`, `makeKeyAndOrderFront`, or Tauri's `set_focus` in tests.
- Fixture and overlay windows are non-activating panels (`NSWindowStyleMaskNonactivatingPanel`), shown with `orderFrontRegardless`. They don't become key unless a test needs keyboard input.
- `tools/macos-dev-host/run.sh` already launches with `open -g`; don't add anything that brings the host or its child to the front.
- Announce live runs that record the real screen, camera or mic (start and end banner) and hold `scripts/lib/live.sh`'s lock so only one runs at a time.

## Git
The owner allows any git operations needed to get work done: branches, commits, worktrees, merges, rebases, pushes to origin (a PUBLIC GitHub repo, so never commit secrets or recordings), and PRs.

## iPhone and iPad companion work

The plan is docs/IOS_PLAN.md; it is frozen. These rules are copied from its Part C (C.1 to C.4, C.6, C.7) and bind every session that works a Part E task.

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

### C.6 Shared contracts

The project folder format, the JSON shapes that cross the Rust/Swift boundary, the device-link
protocol and the caption markers are defined once, in desktop-repo code, and specified in Part G.
To change one: desktop PR first (code, tests, ADR), then `just engine-bump` in the iOS repo. Never
define a second copy of a shared type by hand where a generated or tested mirror is prescribed.

### C.7 What "done" means

- A task: every acceptance check passed in this session, STATUS ticked, committed.
- A milestone: all its tasks done, `just check` green locally, CI green, the milestone's section
  of `docs/MANUAL_TEST.md` written, and the ★ gate passed by the owner.


### Cross-version compatibility (owner rule, 2026-12-04)

Every Mac and iPhone/iPad version must keep working with every other version, older or newer.

- Never break communication with an older Mac or iOS build. A new capability turns on only when
  both sides advertise it (a feature in `hello_ok.features` or a request field); otherwise the
  existing path is used, and the UI says when a capability is missing because the other side is
  older.
- The device-link protocol stays version 1. Changes are additive and flag-gated: optional keys and
  new features only; no field is removed, renamed or changed in meaning; unknown keys and values
  still decode; golden bytes of existing messages do not change.
- Project-format and shared JSON changes (Part G) are additive only, and unknown fields are
  preserved when a file is read and written back.
- Every change to a shared contract gets old-peer tests: a client without the new feature against
  a new server, and a new client against a server without it (loopback, as in `SCLinkTests`).
