set -eo pipefail
export PATH="$HOME/.cargo/bin:/usr/local/bin:$PATH"
export ANDROID_HOME="$HOME/Android/Sdk"
[ -d /usr/local/lib/android/sdk ] && export ANDROID_HOME=/usr/local/lib/android/sdk
export PATH="$ANDROID_HOME/emulator:$ANDROID_HOME/platform-tools:$ANDROID_HOME/cmdline-tools/latest/bin:$PATH"
export ANDROID_NDK_ROOT="$(find "$ANDROID_HOME/ndk" -mindepth 1 -maxdepth 1 -type d|sort -V|tail -1)"
export ANDROID_NDK_HOME=$ANDROID_NDK_ROOT
echo "$ANDROID_NDK_ROOT"
export PATH="$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin:$PATH"
export JAVA_HOME=$(dirname "$(dirname "$(readlink -f "$(which java)")")")
export ANDROID_USER_HOME="$HOME/.android"
export ANDROID_AVD_HOME="$ANDROID_USER_HOME/avd"
mkdir -p "$ANDROID_AVD_HOME"
ls -l /dev/kvm
sudo chmod 660 /dev/kvm
sudo setfacl -m u:"$USER":rw /dev/kvm || sudo chgrp "$(id -gn)" /dev/kvm
(
  set +o pipefail
  yes | sdkmanager 'system-images;android-35;google_apis;x86_64' >/dev/null
  echo no | avdmanager create avd -f -n sm -p "$ANDROID_AVD_HOME/sm.avd" -k 'system-images;android-35;google_apis;x86_64'
  test -s "$ANDROID_AVD_HOME/sm.avd/config.ini"
  printf 'avd.ini.encoding=UTF-8\npath=%s/sm.avd\ntarget=android-35\n' "$ANDROID_AVD_HOME" > "$ANDROID_AVD_HOME/sm.ini"
  emulator -list-avds
  emulator -avd sm -no-window -no-audio -no-boot-anim -no-snapshot -gpu swiftshader >evidence/emulator.log 2>&1
) &
boot_pid=$!
rustup toolchain install 1.100.1 --profile minimal
rustup override set 1.100.1
rustc -vV
rustup target add x86_64-linux-android aarch64-linux-android
bash prepare.sh
export CC_x86_64_linux_android=x86_64-linux-android26-clang
export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER=$CC_x86_64_linux_android
export AR_x86_64_linux_android=llvm-ar
export CC_aarch64_linux_android=aarch64-linux-android26-clang
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$CC_aarch64_linux_android
export AR_aarch64_linux_android=llvm-ar
export CXXSTDLIB=c++_shared
rc=0
for target in x86_64-linux-android aarch64-linux-android; do
  cargo build --locked --release --target "$target" >"evidence/$target.log" 2>&1 && file "target/$target/release/sm-probe" || rc=1
  tail -10 "evidence/$target.log"
done
test -x target/x86_64-linux-android/release/sm-probe
kill -0 "$boot_pid" || { tail -50 evidence/emulator.log; exit 1; }
timeout 100 adb wait-for-device
timeout 120 bash -c 'until adb shell getprop sys.boot_completed | grep -q 1; do sleep 3; done'
adb shell getprop ro.build.version.sdk
adb shell getprop ro.product.cpu.abi
adb push "$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/x86_64-linux-android/libc++_shared.so" /data/local/tmp/
adb push target/x86_64-linux-android/release/sm-probe /data/local/tmp/
adb shell chmod 755 /data/local/tmp/sm-probe
adb shell LD_LIBRARY_PATH=/data/local/tmp /data/local/tmp/sm-probe | tee evidence/jit.txt
adb shell LD_LIBRARY_PATH=/data/local/tmp /data/local/tmp/sm-probe --no-jit | tee evidence/off.txt
grep -q 'ION_ENABLE=1' evidence/jit.txt
grep -q 'ION_ENABLE=0' evidence/off.txt
adb emu kill
exit $rc
