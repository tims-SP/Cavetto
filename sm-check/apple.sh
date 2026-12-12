set -eo pipefail
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
xcodebuild -version
xcrun --sdk iphoneos --show-sdk-version
xcrun simctl list devices available | grep 'iPhone' | head -5 || true
rustup toolchain install 1.100.1 --profile minimal
rustup override set 1.100.1
rustc -vV
bash prepare.sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
sed -i.bak 's/mozjs="=0.29.1"/mozjs={version="=0.29.1", default-features=false, features=["intl","libz-sys"]}/' Cargo.toml
export MOZJS_FROM_SOURCE=1
export TARGET_CC=clang TARGET_CXX=clang++ TARGET_AR=ar
unset SDKROOT
python3 ios-source.py
export IPHONEOS_DEPLOYMENT_TARGET=16.0
export HOST_CFLAGS="-mmacosx-version-min=14.0"
export HOST_CXXFLAGS="-mmacosx-version-min=14.0"
export TARGET_CFLAGS="-mios-version-min=16.0"
export TARGET_CXXFLAGS="-mios-version-min=16.0"
export LIBCLANG_PATH="$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib"
test_ios() {
  target=$1
  echo "Testing $target"
  cargo build --locked --release --target "$target" > "evidence/$target.log" 2>&1 || {
    grep -Ei 'error:|fatal |Killed:|fatal error|undefined symbol' "evidence/$target.log" | cut -c1-250 | tail -20 || true
    find "target/$target" -name nsinstall_real -exec xcrun vtool -show-build {} \; || true
    return 1
  }
  shasum -a 256 "target/$target/release/sm-probe" | tee "evidence/$target.sha256"
  find "target/$target" -name js-confdefs.h -exec grep -E "JS_CODEGEN|JS_USE_APPLE_FAST_WX|PORTABLE_BASELINE" {} \; | tee "evidence/$target-defines.txt"
  file "target/$target/release/sm-probe"
  xcrun vtool -show-build "target/$target/release/sm-probe" | tee "evidence/$target-build.txt"
}
rc=0
if test_ios aarch64-apple-ios-sim; then
  udid=$(xcrun simctl list devices available -j | python3 -c 'import sys,json;print(next(x["udid"] for devices in json.load(sys.stdin)["devices"].values() for x in devices if x["name"].startswith("iPhone")))')
  xcrun simctl boot "$udid" || true
  xcrun simctl bootstatus "$udid" -b
  xcrun simctl spawn "$udid" "$PWD/target/aarch64-apple-ios-sim/release/sm-probe" --no-jit | tee evidence/simulator.txt || rc=1
else
  rc=1
fi
test_ios aarch64-apple-ios || rc=1
exit "$rc"
