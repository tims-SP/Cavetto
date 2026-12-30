#!/bin/bash
set -euo pipefail
tag="$1"; target="$2"; count="$3"
case "$target" in native|web);;*)exit 2;;esac
test ! -e "$I/$tag"
rc=0
"$I/run" dx bash -s -- "$tag" "$target" "$count" "$(git -C "$N" rev-parse HEAD)" "${5:-v2}" "${4:-}" > "$E/$tag.log" 2>&1 <<'INNER' || rc=$?
set -euo pipefail
if [ -n "$6" ]; then cd /tmp/"$6";test "$(cat revision)" = "$4";else test "$(cat /tmp/next-revision)" = "$4";fi
echo "$4"
sha256sum dist/uikit-showcase.debug.js
dir=/tmp/"$1"
mkdir "$dir"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
chown nobody:nogroup "$dir" "$tmp"
flags=()
if [ "$5" = v2 ];then flags+=(--archive-motion-trace);fi
if [ "$2" = native ];then flags+=(--native-host target/release/cavetto-dev-host);else flags+=(--bridge-bin target/release/cavetto-web-bridge);fi
setpriv --reuid=nobody --regid=nogroup --clear-groups env HOME="$tmp" PATH=/opt/test-browser:/opt/qa/bin:/usr/local/bin:/usr/bin:/bin PYTHONDONTWRITEBYTECODE=1 RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null timeout -k 12s 600s python3 -Bu tools/e2e/run-uikit-cli-suite.py --cli-bin target/release/cavetto-dev "${flags[@]}" --remount-cycles "$3" --screenshots-dir "$dir/screens" --out "$dir/report.json"
INNER
"$I/run" docker cp "cavetto-p0:/tmp/$tag" "$I/$tag"
echo "$tag $rc"
exit "$rc"
