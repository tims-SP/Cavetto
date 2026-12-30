set -e
cd local
curl --retry 2 -fLsS https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.130/wasm-bindgen-0.2.130-aarch64-apple-darwin.tar.gz -o wb.tgz
tar xzf wb.tgz --strip-components=1 -C bin wasm-bindgen-0.2.130-aarch64-apple-darwin/wasm-bindgen
curl --retry 2 -fLsS https://github.com/WebAssembly/wasi-sdk/releases/download/wasi-sdk-35/wasi-sdk-35.0-arm64-macos.tar.gz -o wasi.tgz
tar xzf wasi.tgz
