#!/bin/bash
# Start a new, uniquely named emulator in an empty directory. Source its
# device.sh only after validating the AVD name. Do not reuse an old port.
set -euo pipefail
umask 077
r=${2:?Expected a dedicated output directory}
mkdir -p "$r"
r=$(cd "$r" && pwd)
case "${1:-}" in
 standard) shape="1920 1200 240 landscape" ;;
 phone) shape="1080 2280 420 portrait" ;;
 *) echo 'Use standard or phone and an output directory' >&2; exit 64 ;;
esac
test "$(sysctl -n kern.memorystatus_vm_pressure_level)" = 1
run=$(mktemp -d "$r/run-$1-XXXXXXXX")
echo "$run"
name="Cavetto-${run##*/}"
export ANDROID_AVD_HOME="$run/avd"
mkdir "$ANDROID_AVD_HOME"
echo no | avdmanager create avd -n "$name" -k 'system-images;android-35;google_apis;arm64-v8a' --device pixel_6 > "$run/create.log" 2>&1
python3 - "$run" "$name" $shape <<'PY'
from pathlib import Path
import re, socket, subprocess, sys
r=Path(sys.argv[1])
cfg=r/'avd'/(sys.argv[2]+'.avd')/'config.ini'
txt=cfg.read_text()
w,h,d,o=sys.argv[3:]
for key,val in {'hw.lcd.width':w,'hw.lcd.height':h,'hw.lcd.density':d,'skin.name':w+'x'+h,'hw.initialOrientation':o}.items():
 txt=re.sub('^'+re.escape(key)+'=.*$','',txt,flags=re.M)+'\n'+key+'='+str(val)+'\n'
cfg.write_text(txt)
devices=subprocess.check_output(['adb','devices'],text=True)
for port in range(5580,5680,2):
 if f'emulator-{port}' in devices: continue
 try:
  with socket.socket() as a,socket.socket() as b:
   a.bind(('127.0.0.1',port)); b.bind(('127.0.0.1',port+1))
 except OSError:continue
 (r/'port').write_text(str(port)); break
else: raise RuntimeError('no free port')
PY
port=$(cat "$run/port")
nohup emulator -avd "$name" -port "$port" -no-window -no-audio -no-boot-anim -gpu host -accel on -cores 2 -no-snapshot -no-metrics >"$run/emulator.log" 2>&1 </dev/null &
pid=$!
echo "$pid" > "$run/pid"
export ANDROID_SERIAL=emulator-$port
for _ in {1..100}; do
 kill -0 "$pid" || exit 3
 if test "$(adb -s "$ANDROID_SERIAL" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1; then break; fi
 sleep 2
done
printf 'export ANDROID_SERIAL=%q ANDROID_AVD_HOME=%q\nname=%q\n' "$ANDROID_SERIAL" "$ANDROID_AVD_HOME" "$name" > "$run/device.sh"
cat >> "$run/device.sh" <<'END'
verify_avd() {
 test "$(adb -s "$ANDROID_SERIAL" emu avd name | head -1 | tr -d '\r')" = "$name" &&
 test "$(adb -s "$ANDROID_SERIAL" shell getprop ro.product.cpu.abi | tr -d '\r')" = arm64-v8a &&
 test "$(adb -s "$ANDROID_SERIAL" shell getprop sys.boot_completed | tr -d '\r')" = 1
}
verify_avd
END
source "$run/device.sh"
adb -s "$ANDROID_SERIAL" shell wm size
adb -s "$ANDROID_SERIAL" shell wm density
