#!/bin/bash
# iOS build check (docs/IOS_PLAN.md D1.3): clippy -D warnings for the engine crates the iPhone and
# iPad app links without Skia. The Skia-linked crates (text, player, export) are checked in the
# simple-capture-ios repo's CI. A target that is not installed is skipped with a message.
set -euo pipefail
cd "$(dirname "$0")/../.."
PKGS=(-p simple-capture-geometry -p simple-capture-core -p simple-capture-platform
    -p simple-capture-decode -p simple-capture-render -p simple-capture-record
    -p simple-capture-av-apple)
INSTALLED=$(rustup target list --installed)
for t in aarch64-apple-ios aarch64-apple-ios-sim; do
    if ! grep -qx "$t" <<<"$INSTALLED"; then
        echo "ios-check: SKIPPED $t (not installed; rustup target add $t)"
        continue
    fi
    echo "ios-check: clippy $t"
    cargo clippy --locked --target "$t" "${PKGS[@]}" -- -D warnings
done
echo "ios-check: ok"
