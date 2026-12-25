#!/usr/bin/env bash
set -euo pipefail
tag=$1
kind=$2
[[ $tag =~ ^blur-7231-[a-z0-9_-]+$ ]]
[[ $kind = linux || $kind = web ]]
test ! -e "$E/$tag"
rc=0
"$I/run" dx bash -ec '
set -euo pipefail
cd /tmp/flow-r18-a
test "$(cat revision)" = 7231c6eb4a016bb20d35185b676cb3763945c366
sha256sum -c build.sha256
out=/tmp/$1
mkdir "$out"
tmp=$(mktemp -d)
trap '\''rm -rf "$tmp"'\'' EXIT
chown nobody:nogroup "$out" "$tmp"
if [[ $2 = web ]]; then
 sha256sum -c preview.sha256
 args=(tools/e2e/run-web-rendering.py --cli target/release/cavetto-dev --web-bridge target/release/cavetto-web-bridge --executable /opt/test-browser/chromium --out "$out/effects")
else
 args=(tools/e2e/run-xvfb-e2e.py --app-bin target/release/cavetto-dev-host --cli-bin target/release/cavetto-dev --framework uikit --uikit-renderer cpu --bundle dist/uikit-showcase.debug.js --mode full --profile debug --steps 20 --out-dir "$out/effects")
fi
setpriv --reuid=nobody --regid=nogroup --clear-groups env HOME="$tmp" PATH=/opt/test-browser:/opt/test/bin:/usr/local/bin:/usr/bin:/bin PYTHONDONTWRITEBYTECODE=1 RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null timeout -k 10s 530s python3 -Bu "${args[@]}"
' -- "$tag" "$kind" || rc=$?
docker cp "cavetto-p0:/tmp/$tag" "$E/$tag"
echo "$tag $rc"
exit "$rc"
