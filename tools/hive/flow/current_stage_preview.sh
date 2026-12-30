#!/usr/bin/env bash
set -euo pipefail
cd "$I/verified/project-q1-verify-r1"
rev=04eae8fabc12af2156f1f7947fdc3c1dbe459a00
test "$(git rev-parse HEAD)" = "$rev"
test -z "$(git status --porcelain)"
for t in master worker; do test "$(cat "$I/plans/rune-04ea-$t/work-sha")" = "$rev"; done
test ! -e pkg
echo "$rev"
export CARGO_INCREMENTAL=0 CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=2 WASI_SDK_PATH="$P/local/wasi-sdk-35.0-arm64-macos"
export CARGO_TARGET_DIR="$P/local/web-target"
cargo build --locked -p cavetto-rune-web-host --target wasm32-unknown-unknown --release
"$P/local/bin/wasm-bindgen" --target web --out-dir pkg "$P/local/web-target/wasm32-unknown-unknown/release/cavetto_rune_web_host.wasm"
node tools/verify-web-abi.mjs --stage-fonts
export CARGO_TARGET_DIR="$P/local/engine-target" CARGO_PROFILE_DEV_DEBUG=0
/bin/bash tools/build-core-web.sh
python3 -B tools/build_media.py wasm --offline --out pkg/cavetto_video.wasm
node tools/verify-web-abi.mjs --wasm=pkg/cavetto_rune_web_host_bg.wasm --video=pkg/cavetto_video.wasm --binding=pkg/cavetto_rune_web_host.js
shasum -a 256 pkg/*.wasm
test -z "$(git status --porcelain)"
COPYFILE_DISABLE=1 tar --no-xattrs -cf - pkg | "$I/run" dx bash -ec '
cd /tmp/rune-04ea-a
test "$(cat revision)" = "$1"
test ! -e pkg
tar --no-same-owner -xf -
sha256sum pkg/*.wasm | tee preview.sha256' -- "$rev"
