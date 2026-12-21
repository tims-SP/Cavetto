#!/usr/bin/env bash
# Exercise the production Linux provider with a disposable, private Secret Service.
set -euo pipefail
umask 077
ulimit -c 0
cd "$(dirname "$0")/../.."
for command in dbus-run-session gnome-keyring-daemon gdbus timeout python3; do
    if ! command -v "$command" >/dev/null; then
        echo "Missing Linux credential test dependency: $command" >&2
        exit 1
    fi
done

artifacts=$(cargo build --locked -p cavetto-capability-gateway -p cavetto-core \
    --features cavetto-capability-gateway/linux-secret-service \
    --example verify_linux_credentials --example verify_linux_credential_lifecycle \
    --message-format=json-render-diagnostics | python3 -c '
import json, sys
executables = [msg for msg in map(json.loads, sys.stdin) if msg.get("executable")]
for name in ("verify_linux_credentials", "verify_linux_credential_lifecycle"):
    paths = [msg["executable"] for msg in executables if msg["target"]["name"] == name]
    if len(paths) != 1 or "\n" in paths[0]:
        sys.exit(f"expected one {name} test executable")
    print(paths[0])')
mapfile -t binaries <<<"$artifacts"

# Keep Unix socket paths short and make accidental use of a real login session impossible.
root=$(mktemp -d /tmp/cavetto-credentials.XXXXXXXX)
trap 'rm -rf -- "$root"' EXIT
mkdir "$root"/{runtime,data,config,cache}
touch "$root/.cavetto-keyring-fixture"
env -i PATH="$PATH" LANG=C.UTF-8 LD_LIBRARY_PATH="${LD_LIBRARY_PATH:-}" \
    HOME="$root" TMPDIR="$root" XDG_RUNTIME_DIR="$root/runtime" \
    XDG_DATA_HOME="$root/data" XDG_CONFIG_HOME="$root/config" XDG_CACHE_HOME="$root/cache" \
    timeout --kill-after=3 120 dbus-run-session -- bash --noprofile --norc -s -- "${binaries[@]}" <<'SESSION'
set -euo pipefail
test -n "$DBUS_SESSION_BUS_ADDRESS"
DBUS_SESSION_BUS_ADDRESS="unix:path=$HOME/not-a-bus" CAVETTO_KEYRING_FIXTURE=missing "$1"
# The password is never an argument, environment variable or logged value.
password=$(cat /proc/sys/kernel/random/uuid)
start_keyring() {
    printf '%s' "$password" | gnome-keyring-daemon --foreground \
        --components=secrets --unlock --control-directory="$XDG_RUNTIME_DIR/keyring" >"$HOME/daemon.log" 2>&1 &
    daemon=$!
    trap 'kill -TERM "$daemon" 2>/dev/null || true; wait "$daemon" || true' EXIT
    gdbus wait --session --timeout 15 org.freedesktop.secrets
}
start_keyring
# The checker verifies that this exact PID owns the name before using the service.
CAVETTO_KEYRING_FIXTURE="$daemon" "$1"
# Exercise recovery in a new daemon with the same isolated keyring.
kill -TERM "$daemon"
wait "$daemon" || true
trap - EXIT
start_keyring
unset password
# Test Core across separate processes. A disconnected keyring must block
# removal of the selected sandbox without disabling an unrelated application.
CAVETTO_KEYRING_FIXTURE="$daemon" "$2" prepare
DBUS_SESSION_BUS_ADDRESS="unix:path=$HOME/not-a-bus" CAVETTO_KEYRING_FIXTURE=missing "$2" offline
CAVETTO_KEYRING_FIXTURE="$daemon" "$2" recover
# The final check inspects the keyring for leftovers from both fixtures.
CAVETTO_KEYRING_FIXTURE="$daemon" CAVETTO_KEYRING_RETRY=1 "$1"
SESSION
