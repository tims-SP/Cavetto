#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
: "${WASI_SDK_PATH:?Set WASI_SDK_PATH to the WASI SDK 35 directory}"
export CC_wasm32_wasip1="$WASI_SDK_PATH/bin/clang"
export CXX_wasm32_wasip1="$WASI_SDK_PATH/bin/clang++"
export AR_wasm32_wasip1="$WASI_SDK_PATH/bin/llvm-ar"
lib="$WASI_SDK_PATH/share/wasi-sysroot/lib/wasm32-wasip1"
export CARGO_TARGET_WASM32_WASIP1_RUSTFLAGS="-L native=$lib -C link-arg=-zstack-size=4194304"
export CARGO_TARGET_DIR="$PWD/crates/cavetto-core/target"
mkdir -p pkg
cargo rustc --locked --manifest-path crates/cavetto-core/Cargo.toml --target wasm32-wasip1 \
  --example "${1:-web}" -- -L "native=$lib/noeh" -l static=c++ -l static=c++abi -C link-arg=--strip-debug
if [ "${1:-web}" = web ]; then
  cp "$CARGO_TARGET_DIR/wasm32-wasip1/debug/examples/web.wasm" pkg/cavetto_spidermonkey.wasm
fi
