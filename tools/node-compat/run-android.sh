#!/usr/bin/env bash
set -euo pipefail
exe="$(cat results/node-compat/android-exe.txt)"
cpp="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/x86_64-linux-android/libc++_shared.so"
adb push "$exe" /data/local/tmp/cavetto-node-async
adb push "$cpp" /data/local/tmp/libc++_shared.so
adb shell chmod 755 /data/local/tmp/cavetto-node-async
adb shell 'TMPDIR=/data/local/tmp LD_LIBRARY_PATH=/data/local/tmp /data/local/tmp/cavetto-node-async --nocapture' | tee results/node-compat/android-test.log
