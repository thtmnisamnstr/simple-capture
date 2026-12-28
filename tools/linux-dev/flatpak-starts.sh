#!/usr/bin/env bash
# Installs a Flatpak bundle for this user, starts the app for 25 s inside tools/linux-dev/headless.sh
# and fails unless it starts, stays up and reaches the desktop portal through xdg-dbus-proxy (ADR-102).
#   tools/linux-dev/flatpak-starts.sh simple-capture-x86_64.flatpak
set -euo pipefail
cd "$(dirname "$0")/../.."
ID=io.github.thtmnisamnstr.simple-capture
LOG=$(mktemp)
flatpak install --user -y --noninteractive "$1"
# The headless session has its own XDG_DATA_HOME; --user installs live in the real one.
data=${XDG_DATA_HOME:-$HOME/.local/share}
code=0
tools/linux-dev/headless.sh env XDG_DATA_HOME="$data" timeout 25 flatpak run "$ID" 2> "$LOG" || code=$?
cat "$LOG"
fail() { echo "flatpak-starts: $1" >&2; exit 1; }
[ "$code" = 124 ] || fail "the app exited early (code $code)"
grep -q '^SC_READY' "$LOG" || fail "the app never became ready"
grep -q 'sc_capture_linux::imp::portal: portal:' "$LOG" || fail "the app never asked the portal"
if grep -E 'handshake failed|Invalid message header' "$LOG"; then fail "no connection to the desktop portal"; fi
echo "flatpak-starts: ok"
