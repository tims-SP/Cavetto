#!/usr/bin/env bash
set -euo pipefail
name=$1
field=$2
revision=$3
mode=$4
[[ $name =~ ^host-[a-z0-9-]{1,35}$ && $field =~ ^[a-z0-9-]+$ && $revision =~ ^[a-f0-9]{40}$ ]]
trees=$(python3 -B "$I/../flow/tree_paths.py")
cd "$trees/$field"
test "$(git rev-parse HEAD)" = "$revision"
test -z "$(git status --porcelain)"
for actor in master worker;do
  plan="$I/plans/$name-$actor"
  test "$(cat "$plan/work-sha")" = "$revision"
  grep -q "$BASE" "$plan/plan"
  grep -q "$BASE" "$plan/audit"
  grep -qE '^本次检查退出码 [02]( |$)' "$plan/audit"
done
case "$mode" in
  desktop)
    git archive "$revision" | "$I/run" dx bash -ec '
      set -euo pipefail
      root=/tmp/"$1"-linux
      mkdir "$root"
      cd "$root"
      tar --no-same-owner -xf -
      printf "%s\n" "$2" >revision
      chmod 755 .
      cmp package-lock.json /next/package-lock.json
      cmp tools/node-compat/package-lock.json /next/tools/node-compat/package-lock.json
      ln -s /next/node_modules node_modules
      ln -s /next/tools/node-compat/node_modules tools/node-compat/node_modules
      mkdir -p target/release
      node tools/build.mjs --all --profile=release
      export CARGO_TARGET_DIR=/next/target CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=3 CARGO_INCREMENTAL=0
      cargo build --locked --release -p cavetto-dev-cli -p cavetto-dev-host
      for n in cavetto-dev cavetto-dev-host;do
        cp /next/target/release/"$n" target/release/
        test -x target/release/"$n"
      done
      sha256sum revision target/release/* dist/*.js* tools/e2e/*.py apps/foundation/welcome.xml >build.sha256
      sha256sum -c --quiet build.sha256
      sha256sum build.sha256
    ' -- "$name" "$revision"
    ;;
  web)
    out="$I/$name-web"
    test ! -e "$out"
    export WASI_SDK_PATH="$P/local/wasi-sdk-35.0-arm64-macos" CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 CARGO_NET_OFFLINE=true
    export CARGO_TARGET_DIR="$P/local/engine-target" CARGO_PROFILE_DEV_DEBUG=0 PATH="$P/local/bin:$PATH"
    python3 -B tools/package_web.py --out "$out"
    test -z "$(git status --porcelain)"
    test "$(git rev-parse HEAD)" = "$revision"
    (cd "$out";find . -type f -print0 | LC_ALL=C sort -z | xargs -0 shasum -a 256) >"$E/$name-site.sha256"
    "$I/run" dx test ! -e "/tmp/$name-web"
    "$I/run" docker cp "$out" "cavetto-p0:/tmp/$name-web"
    "$I/run" docker cp "$E/$name-site.sha256" "cavetto-p0:/tmp/$name-site.sha256"
    "$I/run" dx bash -ec 'cd /tmp/"$1"-web;sha256sum -c --quiet /tmp/"$1"-site.sha256; sha256sum /tmp/"$1"-site.sha256' -- "$name"
    ;;
  *) exit 2;;
esac
echo "STAGED $name $mode $revision"
