set -eu
source /opt/qa/bin/activate
cd /candidate
mkdir -p "$1"
mkdir -p bin target/release
cp /src/target/release/cavetto-{dev,dev-host,web-bridge} target/release/
cp target/release/cavetto-{dev,web-bridge} bin/
cp -R /src/pkg .
node tools/verify-web-abi.mjs --wasm=pkg/cavetto_rune_web_host_bg.wasm --video=pkg/cavetto_video.wasm --binding=pkg/cavetto_rune_web_host.js
for target in linux web; do python3 tools/package_interactive.py $target "$1/kit-$target"; done
sha256sum bin/* target/release/cavetto-dev-host pkg/*.wasm dist/uikit-showcase.debug.js platforms/web/cavetto-web-runtime.* >"$1/checksums"
