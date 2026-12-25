#!/usr/bin/env bash
set -euo pipefail
name=$1
rev=$2
repo=$I/verified/project-q1-verify-r1
test "$(git -C "$repo" rev-parse HEAD)" = "$rev"
test -z "$(git -C "$repo" status --porcelain)"
for t in master worker; do test "$(cat "$I/plans/rune-04ea-$t/work-sha")" = "$rev"; done
[[ $name =~ ^rune-04ea-[a-z0-9]+$ ]]
git -C "$repo" archive --format=tar "$rev" | "$I/run" dx bash -ec '
set -euo pipefail
st=/tmp/"$1"
mkdir "$st"
cd "$st"
tar --no-same-owner -xf -
printf "%s\n" "$2" >revision
chmod 755 .
cmp package-lock.json /next/package-lock.json
cmp tools/node-compat/package-lock.json /next/tools/node-compat/package-lock.json
ln -s /next/node_modules node_modules
ln -s /next/tools/node-compat/node_modules tools/node-compat/node_modules
mkdir -p target/release
node tools/build.mjs --all --profile=debug
node tools/build.mjs --all --profile=release
export CARGO_TARGET_DIR=/next/target CARGO_INCREMENTAL=0 CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=3
cargo build --locked --release -p cavetto-dev-cli -p cavetto-dev-host
for n in cavetto-dev cavetto-dev-host cavetto-web-bridge;do
  test -x /next/target/release/"$n"
  cp /next/target/release/"$n" target/release/
done
sha256sum revision target/release/* dist/uikit-showcase.debug.js | tee build.sha256
cat revision
' -- "$name" "$rev"
