set -e
export WASI_SDK_PATH="$PWD/local/wasi-sdk-35.0-arm64-macos"
export CARGO_TARGET_DIR="$PWD/local/engine-target" CARGO_BUILD_JOBS=3 CARGO_PROFILE_DEV_DEBUG=0
cd work
bash <(sed -e "s|cd .*dirname.*|:|" -e "s/ -euo / -eo /" tools/build-core-web.sh)
