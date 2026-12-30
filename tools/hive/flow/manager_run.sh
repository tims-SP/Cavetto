#!/bin/bash
# Called only by the four fixed manager cases. Run in an isolated display and home.
set -euo pipefail
name=$1
revision=$2
seal=$3
key=$4
token=$5
[[ $name =~ ^linuxmanager-[0-9a-f]{4,12}$ && $revision =~ ^[0-9a-f]{40}$ && $seal =~ ^[0-9a-f]{64}$ && $token =~ ^[a-f0-9]{32}$ ]]
cd "/tmp/$name"
test "$(cat revision)" = "$revision"
echo "$seal  manager.sha256" | sha256sum --quiet -c -
sha256sum --quiet -c manager.sha256
sha256sum desktop
kit=/tmp/flow-kit-e951/cavetto-dev
(cd "$kit";sha256sum --quiet -c SHA256SUMS)
if [[ "$key" == catalog ]];then
  export CARGO_TARGET_DIR=/next/target CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=3
  cargo test --locked --release --offline -p cavetto-dev-host --features bundled-desktop --lib -- sm_host::desktop::scan_schedule_tests:: --test-threads=1
  exit 0
fi
case "$key" in
  ecosystem) flags=(--executable /opt/test-browser/chromium) ;;
  install) flags=() ;;
  compact) flags=(--compact) ;;
  repair) flags=(--repair) ;;
  *) exit 2 ;;
esac
libs=
if [[ "$key" != compact && ! -f /usr/share/xdg-desktop-portal/portals/gtk.portal ]];then
  candidates=(/tmp/portal-bundle.*/usr/share/xdg-desktop-portal/portals/gtk.portal)
  [[ ${#candidates[@]} == 1 && -f ${candidates[0]} ]]
  stack=${candidates[0]%/usr/share/*}
  [[ "$stack" =~ ^/tmp/portal-bundle\.[a-zA-Z0-9]+$ && $(stat -c "%U:%a" "$stack") == "root:755" ]]
  sum=$(cd "$stack"; find usr/lib/aarch64-linux-gnu lib/aarch64-linux-gnu usr/libexec usr/share/xdg-desktop-portal/portals -type f -print0 | LC_ALL=C sort -z |xargs -0 sha256sum |sha256sum)
  [[ ${sum%% *} == 15fefa44c630240209c5ec690c0f4a386ce468763225a2b890c9ebcdd5bde9cc ]]
  printf 'portable portal %s\n' "${sum%% *}"
  libs="$stack/usr/lib/aarch64-linux-gnu:$stack/lib/aarch64-linux-gnu"
  flags+=(--portal-prefix "$stack/usr")
fi
state=$(mktemp -d /tmp/linuxmanager-home.XXXXXXXX)
trap 'rm -rf "$state"' EXIT
mkdir -m700 "$state/.npm"
cp -a /root/.npm/_cacache "$state/.npm/_cacache"
chown -R nobody:nogroup "$state"
out=/tmp/manager-"$token"
mkdir -m700 "$out"
chown nobody:nogroup "$out"
as_user(){
setpriv --reuid=nobody --regid=nogroup --clear-groups env -i HOME="$state" XDG_RUNTIME_DIR="$state" \
  PATH=/opt/test/bin:/usr/local/bin:/usr/bin:/bin LC_ALL=C.UTF-8 RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null LD_LIBRARY_PATH="$libs" \
  PYTHONDONTWRITEBYTECODE=1 timeout -k 8s 790s python3 -B -u "$@"
}
runner=tools/e2e/run-linux-manager.py
if [[ $key == ecosystem ]];then runner=tools/e2e/run-ecosystem.py; fi
as_user "$runner" \
  --desktop "$PWD/desktop" --dev-home "$kit" --sdk "$kit"/cavetto-sdk-*.tgz --out "$out/report" --offline "${flags[@]}"
if [[ $key == ecosystem ]];then
  as_user "$runner" --verify-only --dev-home "$kit" --out "$out/report"
fi
