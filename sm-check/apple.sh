set -eo pipefail
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
xcodebuild -version
xcrun --sdk iphoneos --show-sdk-version
xcrun simctl list devices available | grep 'iPhone' | head -5 || true
rustup toolchain install 1.100.1 --profile minimal
rustup override set 1.100.1
rustc -vV
bash prepare.sh
cargo build --release --locked
target/release/sm-probe | tee evidence/jit.txt
target/release/sm-probe --no-jit | tee evidence/off.txt
python3 native.py
mv native.json evidence/
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
sed -i.bak 's/mozjs="=0.29.1"/mozjs={version="=0.29.1", default-features=false, features=["intl","libz-sys"]}/' Cargo.toml
export MOZJS_FROM_SOURCE=1
export TARGET_CC=clang TARGET_CXX=clang++ TARGET_AR=ar
export IPHONEOS_DEPLOYMENT_TARGET=16.0
export LIBCLANG_PATH="$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib"
rc=0
for target in aarch64-apple-ios aarch64-apple-ios-sim; do
  echo "Testing $target"
  cargo build --locked --release --target "$target" > "evidence/$target.log" 2>&1 && file "target/$target/release/sm-probe" || rc=1
  tail -30 "evidence/$target.log"
done
exit $rc
