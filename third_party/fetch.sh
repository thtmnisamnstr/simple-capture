#!/usr/bin/env bash
set -euo pipefail
. "$(dirname -- "$0")/lib.sh"

for sec in ffmpeg x264 x265 svt-av1 libvpx opus libogg libvorbis libwebp nv-codec-headers gifski; do
    fetch "$sec" >/dev/null
done
fetch gifski license_url license_file license_sha256 >/dev/null

# Outside the checkout: Cargo would take a manifest below a worktree for part of the app's workspace.
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
unpack_gifski "$tmp/gifski"
log "vendor the crates in $(pin gifski lock_file)"
# Into a new folder: cargo vendor keeps a crate that is already there, even an edited one.
vendor=$(gifski_vendor_dir)
rm -rf "$vendor.new"
cargo vendor --quiet --locked --versioned-dirs --manifest-path "$tmp/gifski/Cargo.toml" "$vendor.new" >/dev/null
rm -rf "$vendor"
mv "$vendor.new" "$vendor"
log "all sources present and verified in $TP_DOWNLOADS"
