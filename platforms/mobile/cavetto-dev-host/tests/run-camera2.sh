#!/usr/bin/env bash
# Run only the camera adapter checks in a fresh ART process on an explicitly selected local AVD.
set -euo pipefail
cd "$(dirname "$0")"
sdk="${ANDROID_HOME:?set ANDROID_HOME}"
serial="${1:?pass a local emulator serial}"
adb=("$sdk/platform-tools/adb" -s "$serial")
[[ "$serial" =~ ^emulator-[0-9]+$ && "$("${adb[@]}" shell getprop ro.kernel.qemu)" == 1 ]] || {
    echo "Camera2 checks require a local Android emulator." >&2
    exit 2
}
jar="$sdk/platforms/android-35/android.jar"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
javac --release 17 -cp "$jar" -d "$work" ../app/src/main/java/app/cavetto/devhost/Camera2*.java Camera2SessionTest.java
"$sdk/build-tools/35.0.0/d8" --lib "$jar" --min-api 31 --output "$work" "$work"/app/cavetto/devhost/*.class
remote=$("${adb[@]}" shell mktemp -d /data/local/tmp/cavetto-camera.XXXXXXXX)
[[ "$remote" =~ ^/data/local/tmp/cavetto-camera\.[a-zA-Z0-9]+$ ]]
trap '"${adb[@]}" shell "rm -f $remote/classes.dex && rmdir $remote"; rm -rf -- "$work"' EXIT
"${adb[@]}" push "$work/classes.dex" "$remote/classes.dex"
"${adb[@]}" shell "chmod 444 $remote/classes.dex && CLASSPATH=$remote/classes.dex app_process /system/bin app.cavetto.devhost.Camera2SessionTest"
