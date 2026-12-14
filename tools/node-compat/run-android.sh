#!/usr/bin/env bash
set -euo pipefail
exe="$(cat results/node-compat/android-exe.txt)"
cpp="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/x86_64-linux-android/libc++_shared.so"
adb push "$exe" /data/local/tmp/cavetto-node-async
adb push "$cpp" /data/local/tmp/libc++_shared.so
adb shell chmod 755 /data/local/tmp/cavetto-node-async
adb shell 'TMPDIR=/data/local/tmp LD_LIBRARY_PATH=/data/local/tmp /data/local/tmp/cavetto-node-async --nocapture' | tee results/node-compat/android-test.log

p0="$(cat results/node-compat/android-p0-exe.txt)"
adb push "$p0" /data/local/tmp/cavetto-node-p0
adb shell chmod 755 /data/local/tmp/cavetto-node-p0
adb shell 'TMPDIR=/data/local/tmp LD_LIBRARY_PATH=/data/local/tmp /data/local/tmp/cavetto-node-p0 --nocapture' | tee results/node-compat/android-p0-test.log

fd="$(cat results/node-compat/android-fs-exe.txt)"
adb push "$fd" /data/local/tmp/cavetto-node-fs
adb shell chmod 755 /data/local/tmp/cavetto-node-fs
adb shell 'TMPDIR=/data/local/tmp LD_LIBRARY_PATH=/data/local/tmp /data/local/tmp/cavetto-node-fs --nocapture' | tee results/node-compat/android-fs-test.log

server="$(cat results/node-compat/android-server-exe.txt)"
adb push "$server" /data/local/tmp/cavetto-node-server
adb shell chmod 755 /data/local/tmp/cavetto-node-server
adb shell 'TMPDIR=/data/local/tmp LD_LIBRARY_PATH=/data/local/tmp /data/local/tmp/cavetto-node-server --nocapture' | tee results/node-compat/android-server-test.log

crypto="$(cat results/node-compat/android-crypto-exe.txt)"
adb push "$crypto" /data/local/tmp/cavetto-node-crypto
adb shell chmod 755 /data/local/tmp/cavetto-node-crypto
adb shell 'TMPDIR=/data/local/tmp LD_LIBRARY_PATH=/data/local/tmp /data/local/tmp/cavetto-node-crypto --nocapture' | tee results/node-compat/android-crypto-test.log
