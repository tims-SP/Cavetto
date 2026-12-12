set -eu
export CC_wasm32_wasip1="$WASI_SDK_PATH/bin/clang"
export AR_wasm32_wasip1="$WASI_SDK_PATH/bin/llvm-ar"
mkdir -p wasm-libs
cp "$WASI_SDK_PATH"/share/wasi-sysroot/lib/wasm32-wasi/{libc++.a,libc++abi.a,libwasi-emulated-getpid.a} wasm-libs/
export CARGO_TARGET_WASM32_WASIP1_RUSTFLAGS="-L native=$PWD/wasm-libs -C link-arg=-zstack-size=8388608"
cargo build --release --target wasm32-wasip1 --locked
cp target/wasm32-wasip1/release/sm-probe.wasm engine.wasm
