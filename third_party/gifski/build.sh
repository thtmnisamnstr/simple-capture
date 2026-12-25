#!/usr/bin/env bash
# Usage: third_party/gifski/build.sh [arm64|x86_64|linux|windows]
#   arm64, x86_64  macOS; linux  this Linux machine's arch; windows  x86_64, cross-built with
#   mingw-w64 from Linux
# Builds the gifski CLI from the pinned crates.io source with its default features
# (binary + gifsicle). The "video" feature would link FFmpeg into gifski; it stays off.
set -euo pipefail
. "$(dirname -- "$0")/../lib.sh"

ARCH=${1:-arm64}
EXE=
case "$ARCH-$(uname -m)" in
    arm64-*) TRIPLE=aarch64-apple-darwin; PLAT=macos-arm64 ;;
    x86_64-*) TRIPLE=x86_64-apple-darwin; PLAT=macos-x86_64 ;;
    linux-x86_64) TRIPLE=x86_64-unknown-linux-gnu; PLAT=linux-x86_64 ;;
    linux-aarch64) TRIPLE=aarch64-unknown-linux-gnu; PLAT=linux-arm64 ;;
    windows-*)
        TRIPLE=x86_64-pc-windows-gnu; PLAT=windows-x86_64; EXE=.exe
        export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
        export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar
        rustup target add "$TRIPLE" >/dev/null 2>&1 || true
        ;;
    *) die "unknown target $ARCH" ;;
esac
MAC=false
[[ $TRIPLE == *apple-darwin ]] && MAC=true

VERSION=$(pin gifski version)
LICENSE=$(fetch gifski license_url license_file license_sha256)
SRC="$TP_BUILD/gifski-$VERSION"
OUT="$TP_OUT/$PLAT"
mkdir -p "$OUT"
unpack_gifski "$SRC"
cargo_opts=(--manifest-path "$SRC/Cargo.toml" --locked)
VENDOR=$(gifski_vendor_dir)
# The Flatpak build has no such folder: its CARGO_HOME already names the crates it was given.
if [ -d "$VENDOR" ]; then
    cargo_opts+=(--offline --config 'source.crates-io.replace-with="vendored"'
        --config "source.vendored.directory=\"$VENDOR\"")
fi

$MAC && export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_TARGET_DIR="$TP_BUILD/gifski-target"
export CARGO_PROFILE_RELEASE_LTO=true
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
export CARGO_PROFILE_RELEASE_STRIP=symbols
CARGO_HOME_DIR=${CARGO_HOME:-$HOME/.cargo}
# Panic-location strings would otherwise embed the build machine's home directory.
export RUSTFLAGS="--remap-path-prefix=$CARGO_HOME_DIR=/cargo --remap-path-prefix=$TP_ROOT=third_party ${RUSTFLAGS:-}"

collect_licenses() {
    local d="$OUT/licenses/gifski"
    rm -rf "$d"; mkdir -p "$d"
    cp "$LICENSE" "$d/gifski-LICENSE"
    # CI keeps built helpers until this script changes, so a new text has to change it too.
    local want name
    while read -r want name; do
        [ "$(sha256_of "$TP_ROOT/gifski/$name")" = "$want" ] || die "$name changed: update its sha256 here"
        cp "$TP_ROOT/gifski/$name" "$d/"
    done <<'TEXTS'
8177f97513213526df2cf6184d8ff986c675afb514d4e68a404010521b880643 gifski-gifsicle-COPYING
98efade41b271fbe86ad17363415535d24f6d1ee465c650eec9f8720e8a69f01 gifski-gifsicle-NOTICE.txt
TEXTS
    cargo metadata "${cargo_opts[@]}" --format-version 1 --filter-platform "$TRIPLE" > "$TP_BUILD/gifski-metadata.json"
    python3 - "$TP_BUILD/gifski-metadata.json" "$OUT/gifski.deps.txt" > "$d/gifski-dependencies.txt" <<'PY'
import json, re, sys
from pathlib import Path

packages = {(p["name"], p["version"]): p for p in json.load(open(sys.argv[1]))["packages"]}
compiled = sorted({tuple(line.split()[:2]) for line in open(sys.argv[2]) if not line.startswith("gifski ")})
apache = None
crates, texts, bare = [], {}, []
for name, version in compiled:
    p = packages[(name, version.lstrip("v"))]
    title, spdx = f"{name} {version.lstrip('v')}", p["license"]
    crates.append(f"  {title}: {spdx}")
    files = sorted(f for f in Path(p["manifest_path"]).parent.iterdir()
                   if re.match(r"licen[sc]e|copying|copyright|notice", f.name, re.I))
    apache = apache or next((f.read_text() for f in files if "apache" in f.name.lower()), None)
    if re.search(r" OR |/", spdx) and any("mit" in f.name.lower() for f in files):
        files = [f for f in files if "apache" not in f.name.lower()]
    for f in files:
        texts.setdefault(f.read_text().strip(), []).append(title)
    if not files:
        if "Apache-2.0" not in spdx:
            sys.exit(f"no license text for {title} ({spdx})")
        authors = ", ".join(re.sub(r"\s*<[^>]*>", "", a) for a in p["authors"])
        bare.append(f"{title} (by {authors})")
if bare:
    texts.setdefault(apache.strip(), []).extend(bare)
rule = "=" * 78
print("The Rust crates compiled into the gifski program, and their licenses. imagequant\n"
      "(libimagequant) is GPL-3.0-or-later; gifski itself is AGPL-3.0-or-later (gifski-LICENSE) and\n"
      "contains a port of gifsicle code (gifski-gifsicle-NOTICE.txt).\n")
print("\n".join(crates))
for text, users in texts.items():
    print(f"\n{rule}\n" + "\n".join(users) + f"\n{rule}\n\n{text}")
PY
    grep -q 'Jef Poskanzer' "$d/gifski-dependencies.txt" && grep -q 'GNU GENERAL PUBLIC LICENSE' "$d/gifski-dependencies.txt" ||
        die "the libimagequant notice is missing from $d/gifski-dependencies.txt"
}

log "cargo build gifski $VERSION for $TRIPLE"
cargo build "${cargo_opts[@]}" --release --target "$TRIPLE" --bin gifski

cp "$CARGO_TARGET_DIR/$TRIPLE/release/gifski$EXE" "$OUT/gifski$EXE"
cargo tree "${cargo_opts[@]}" --target "$TRIPLE" -e normal --prefix none \
    --format '{p} {l}' | sort -u > "$OUT/gifski.deps.txt"
collect_licenses
{
    echo "gifski $VERSION ($(pin gifski git_commit)), crate sha256 $(pin gifski sha256)"
    echo "Cargo.lock: third_party/gifski/$(pin gifski lock_file), sha256 $(pin gifski lock_sha256)"
    echo "cargo build --release --locked --target $TRIPLE --bin gifski (default features: binary, gifsicle; no video)"
    echo "MACOSX_DEPLOYMENT_TARGET=${MACOSX_DEPLOYMENT_TARGET:-} lto=true codegen-units=1 strip=symbols"
    rustc -vV
    if $MAC; then otool -L "$OUT/gifski"; vtool -show-build "$OUT/gifski"
    elif [ -n "$EXE" ]; then x86_64-w64-mingw32-objdump -p "$OUT/gifski$EXE" | grep 'DLL Name'
    else ldd "$OUT/gifski"; fi
} > "$OUT/gifski.buildinfo.txt"
[ -z "$EXE" ] && "$OUT/gifski" --version
log "done: $OUT/gifski$EXE"
