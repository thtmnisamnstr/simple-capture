#!/usr/bin/env bash
# Needs ui/node_modules and one finished Skia source build: that build is what downloads FreeType,
# ICU and the rest into the registry's skia-bindings folder.
set -euo pipefail
cd "$(dirname -- "$0")/../.."
version=$(awk '$0 == "name = \"skia-bindings\"" { getline; gsub(/version = |"/, ""); print }' Cargo.lock)
skia=$(cargo metadata --locked --offline --format-version 1 | python3 -c '
import json, os, sys
print(next(os.path.dirname(p["manifest_path"]) for p in json.load(sys.stdin)["packages"] if p["name"] == "skia-bindings"))')/skia
ext="$skia/third_party/externals"
d=third_party/native/all
mkdir -p "$d"
cp "$skia/LICENSE" "$d/skia-LICENSE"
cp "$skia/modules/skcms/LICENSE" "$d/skcms-LICENSE"
cp "$ext/freetype/docs/FTL.TXT" "$d/freetype-FTL.TXT"
sed -n '/^ \* Copyright/,/^ \*\//p' "$ext/freetype/src/base/fthash.c" | sed '$d; s/^ \* \{0,1\}//' > "$d/freetype-fthash-LICENSE"
cp "$ext/harfbuzz/COPYING" "$d/harfbuzz-COPYING"
cp "$ext/icu/LICENSE" "$d/icu-LICENSE"
cp "$ext/libjpeg-turbo/LICENSE.md" "$d/libjpeg-turbo-LICENSE.md"
cp "$ext/libjpeg-turbo/README.ijg" "$d/libjpeg-turbo-README.ijg"
cp "$ext/libpng/LICENSE" "$d/libpng-LICENSE"
cp "$ext/wuffs/LICENSE-MIT" "$d/wuffs-LICENSE-MIT"
cp "$ext/zlib/LICENSE" "$d/zlib-LICENSE"
cp ui/node_modules/svelte/LICENSE.md "$d/svelte-LICENSE.md"
cp ui/node_modules/@tauri-apps/api/LICENSE-MIT "$d/tauri-apps-api-LICENSE-MIT"
echo "$version" > third_party/native/skia-bindings.version
echo "update.sh: texts for skia-bindings $version in $d"
