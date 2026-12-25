#!/usr/bin/env bash
# Usage: scripts/ci/version-check.sh [VERSION]
# The workspace, the Tauri app, the UI and the newest release in the Linux metainfo (the Snap's
# version) must carry one version. VERSION is the tag being released: it must be that version, and
# CHANGELOG.md must have it under a dated heading, `## VERSION (YYYY-MM-DD)`.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version *= *"\(.*\)"/\1/p' Cargo.toml)
tauri=$(python3 -c 'import json; print(json.load(open("app/tauri.conf.json"))["version"])')
ui=$(python3 -c 'import json; print(json.load(open("ui/package.json"))["version"])')
meta=$(sed -n 's/.*<release version="\([^"]*\)".*/\1/p' app/linux/io.github.thtmnisamnstr.simple-capture.metainfo.xml | head -n 1)
echo "Cargo $cargo, Tauri $tauri, UI $ui, metainfo $meta${1:+, tag $1}"
for v in "$tauri" "$ui" "$meta" ${1:+"$1"}; do
  if [ "$v" != "$cargo" ]; then
    echo "version mismatch: expected $cargo everywhere" >&2
    exit 1
  fi
done
if [ $# -gt 0 ]; then
  heading=$(tr -d '\r' < CHANGELOG.md | awk -v v="$1" '$1 == "##" && $2 == v { print; exit }')
  if ! [[ $heading =~ ^'## '[^\ ]+' ('[0-9]{4}-[0-9]{2}-[0-9]{2}')'$ ]]; then
    echo "CHANGELOG.md: expected \"## $1 (YYYY-MM-DD)\", found \"${heading:-no heading for $1}\"" >&2
    exit 1
  fi
fi
