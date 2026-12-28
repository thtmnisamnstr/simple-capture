# Flatpak

`io.github.thtmnisamnstr.simple-capture.yml` builds the app the way Flathub does: offline, from
pinned sources only, on the GNOME 50 runtime.

| Module | What it builds |
| --- | --- |
| `shared/libayatana-appindicator` | the tray library (copied from [flathub/shared-modules](https://github.com/flathub/shared-modules) at the commit in `shared/SHARED_MODULES_COMMIT`) |
| `nasm` | the assembler the x264 and SVT-AV1 builds need; build-only |
| `helpers` | Rust 1.100.1 (`rust-toolchain.toml`'s pin, which Flathub's rust-stable extension trails), unpacked in the build folder; then `sc-ffmpeg`, `sc-ffprobe` and `sc-gifski` with `third_party/ffmpeg/build-linux.sh` and `third_party/gifski/build.sh`, from the tarballs in `third_party/versions.toml` |
| `voice` | text to speech: ONNX Runtime as a static library with `third_party/voice/build.sh`, and the Kokoro voice files, from the files in `third_party/voice/versions.toml` |
| `simple-capture` | gn, then the UI (pnpm, offline), Skia from source (`SKIA_SOURCE_DIR`), the app, and the Rust notices (cargo-about) |

The install layout matches the .deb: the app and helpers in `/app/bin`, fonts, voices and licenses in
`/app/lib/simple-capture` (Tauri's resource folder for `bin/../lib/<product>`).

## Regenerating the source lists

`cargo-sources.json`, `node-sources.json`, `helper-sources.json`, `voice-sources.json`,
`rust-sources.json` and `skia-sources.json` are generated. After changing `Cargo.lock`,
`ui/pnpm-lock.yaml`, `third_party/versions.toml`, `third_party/voice/versions.toml`, the gifski lock
or skia-safe:

```sh
python3 -m venv /tmp/fpgen && /tmp/fpgen/bin/pip install aiohttp tomlkit PyYAML
git clone https://github.com/flatpak/flatpak-builder-tools target/flatpak-builder-tools
/tmp/fpgen/bin/pip install target/flatpak-builder-tools/node
PATH=/tmp/fpgen/bin:$PATH /tmp/fpgen/bin/python packaging/flatpak/generate-sources.py
```

CI (`.github/workflows/flatpak.yml`) fails when a crate, helper or voice pin is missing from the lists.

## Building locally

```sh
flatpak install --user flathub org.gnome.Sdk//50 org.gnome.Platform//50 \
  org.freedesktop.Sdk.Extension.node26//25.08 org.freedesktop.Sdk.Extension.llvm21//25.08 org.flatpak.Builder
flatpak run org.flatpak.Builder --user --install --force-clean build-dir \
  packaging/flatpak/io.github.thtmnisamnstr.simple-capture.yml
flatpak run io.github.thtmnisamnstr.simple-capture
```

A full build takes about an hour on 4 cores (Skia, FFmpeg's encoders and the app).

## Submitting to Flathub

**Not yet.** The owner decided on 2026-12-24 to wait until the Linux build is no longer
experimental. CI keeps building this Flatpak meanwhile.

**This manifest can't be submitted.** Flathub's
[requirements](https://docs.flathub.org/docs/for-app-authors/requirements) (read 2026-12-23) forbid
AI-generated or AI-assisted manifests, even disclosed ones, and submission pull requests opened by
AI agents. This one was written with an AI agent. So, when Linux leaves experimental, the owner:

1. rereads the requirements, and asks Flathub whether the generated source lists
   (`*-sources.json`) may be used;
2. writes a new manifest by hand, without AI help;
3. opens the pull request, and writes its text, themselves, and discloses the AI-assisted code in
   the app as Flathub asks.

What the submission has to cover:

Flathub builds from a manifest in its own repository, where the three `type: dir` sources of a local
build become the release tag:

```yaml
      - type: git
        url: https://github.com/thtmnisamnstr/simple-capture.git
        tag: v0.1.0
        commit: <the tag's commit>
```

(the `helpers` and `voice` modules keep `dest: third_party` and their `skip` lists do not apply to git
sources). Then follow https://docs.flathub.org/docs/for-app-authors/submission: fork
`flathub/flathub`, branch from `new-pr`, add the manifest, the six JSON lists and `shared/`, and
open the pull request. The metainfo's screenshots (`app/linux/screenshots`, made by
`tools/linux-dev/screenshots.sh`) are referenced from the main branch, so merge this branch first.
Until then CI's linter reports `appstream-missing-screenshots` (the URLs 404) and
`appstream-screenshots-not-mirrored-in-ostree` (Flathub's own build mirrors them); both are
expected before the merge.
