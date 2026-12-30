#!/bin/bash
set -eu -o pipefail
name=$1
rev=$2
[[ $name =~ ^linuxmanager-[a-f0-9]{4,12}$ && $rev =~ ^[0-9a-f]{40}$ ]]
cd "$N"
test "$(git rev-parse HEAD)" = "$rev"
test -z "$(git status --porcelain)"
for actor in master worker;do
 plan="$I/plans/$name-$actor"
 test "$(cat "$plan/work-sha")" = "$rev"
 grep -q "$BASE" "$plan/plan"
 grep -q "$BASE" "$plan/audit"
 grep -qE '^本次检查退出码 [02]( |$)' "$plan/audit"
done
git archive "$rev" | "$I/run" dx bash -ec '
 set -euo pipefail
 root=/tmp/"$1"
 mkdir "$root";cd "$root";chmod 755 .
 tar --no-same-owner -xf -
 printf "%s\n" "$2" > revision
 cmp package-lock.json /next/package-lock.json
 cmp tools/node-compat/package-lock.json /next/tools/node-compat/package-lock.json
 ln -s /next/node_modules node_modules
 ln -s /next/tools/node-compat/node_modules tools/node-compat/node_modules
 export CARGO_TARGET_DIR=/next/target CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=3
 node tools/build.mjs --all --profile=release
 cargo build --locked --offline --release -p cavetto-dev-host --features bundled-desktop --bin cavetto
 cp /next/target/release/cavetto desktop; chmod 755 desktop
 kit=/tmp/flow-kit-e951/cavetto-dev
 (cd "$kit"; sha256sum --quiet -c SHA256SUMS)
 sha256sum revision desktop tools/e2e/*.py dist/*.js* "$kit/SHA256SUMS" > manager.sha256
 sha256sum --quiet -c manager.sha256
 sha256sum manager.sha256 desktop "$kit/SHA256SUMS"
' -- "$name" "$rev"
