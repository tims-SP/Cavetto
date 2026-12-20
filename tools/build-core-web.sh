#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
: "${WASI_SDK_PATH:?Set WASI_SDK_PATH to the WASI SDK 35 directory}"
export CC_wasm32_wasip1="$WASI_SDK_PATH/bin/clang"
export CXX_wasm32_wasip1="$WASI_SDK_PATH/bin/clang++"
export AR_wasm32_wasip1="$WASI_SDK_PATH/bin/llvm-ar"
lib="$WASI_SDK_PATH/share/wasi-sysroot/lib/wasm32-wasip1"
# Cargo ignores target-specific rustflags when the runner supplies RUSTFLAGS.
# Pass the final linker's SDK search path directly to the requested example.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/crates/cavetto-spidermonkey/target}"
mkdir -p pkg
example="${1:-web}"
features=()
cargo_config=()
if [ "$example" = web ] && [ "${CAVETTO_WEB_DEVTOOLS:-1}" = 1 ]; then
  features+=(devtools)
fi
if [ "${CAVETTO_NODE_WEB:-0}" = 1 ]; then
  node tools/node-compat/build.cjs --web --bootstrap-only
  features+=(node-compat-web)
  # Keep the broader Worker build debuggable. Crypto provider primitives
  # must be optimized, otherwise portable RSA dominates by an order of magnitude.
  cargo_config=(--config 'profile.dev.package.ring.opt-level=3' --config 'profile.dev.package.aes.opt-level=3')
fi
feature_args=()
if [ ${#features[@]} -gt 0 ]; then
  IFS=,
  feature_args=(--features "${features[*]}")
  unset IFS
fi
cargo "${cargo_config[@]}" rustc "${feature_args[@]}" --locked --manifest-path crates/cavetto-spidermonkey/Cargo.toml --target wasm32-wasip1 \
  --example "$example" -- -L "native=$lib" -C link-arg=-zstack-size=4194304 \
  -L "native=$lib/noeh" -l static=c++ -l static=c++abi -C link-arg=--strip-debug
if [ "$example" = web ]; then
  cp "$CARGO_TARGET_DIR/wasm32-wasip1/debug/examples/web.wasm" pkg/cavetto_spidermonkey.wasm
fi
