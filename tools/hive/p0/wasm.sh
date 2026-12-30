set -e
D=$PWD/local
cd work
export CARGO_TARGET_DIR=$D/web-target CARGO_BUILD_JOBS=4
rustup target add wasm32-unknown-unknown wasm32-wasip1
cargo build --locked -p cavetto-rune-web-host --target wasm32-unknown-unknown --release
"$D/bin/wasm-bindgen" --target web --out-dir pkg "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/cavetto_rune_web_host.wasm"
node tools/verify-web-abi.mjs --stage-fonts
