#!/bin/bash
set -euo pipefail
: "${I:?}"
"$I/run" dx bash -s -- "$1" "$2" <<'CHECK'
set -euo pipefail
test "$(cat /tmp/next-revision)" = "$1"
case "$2" in probe|baseline|correct-profile|verify-profile) ;; *) exit 2;; esac
tmp=$(mktemp -d /tmp/flow-redux.XXXXXXXX); chmod 755 "$tmp"
echo "$tmp"
for p in apps packages shared tools dist renderers assets platforms tsconfig.json package*.json node_modules target; do ln -s /next/"$p" "$tmp/$p"; done
mkdir -p "$tmp/tests/ts" "$tmp/results" "$tmp/home"
chown nobody:nogroup "$tmp/results" "$tmp/home"
src=tests/ts/run-live-intervention-and-replay-e2e.ts
cp "$src" "$tmp/$src"
cp tests/ts/run-runtime-suite.ts "$tmp/tests/ts/"
cd "$tmp"
if [[ "$2" = *profile ]];then
  test -L tools && unlink tools
  cp -a /next/tools tools
  sed -i 's/app_fw = "solid" if framework in ("uikit", "redux") else framework/app_fw = "solid" if framework == "uikit" else framework/' tools/e2e/run-xvfb-e2e.py
fi
if [ "$2" = "probe" ] || [ "$2" = "correct-profile" ];then
python3 -B - "$src" <<'PY'
from pathlib import Path
import sys
p=Path(sys.argv[1])
old='        await client.waitForId("saved-toast", 6000);'
text=p.read_text()
assert text.count(old)==1
p.write_text(text.replace(old,r'''
        console.log("FLOW nativeInput",nativeInput);
        try {
          await client.waitForId("saved-toast", 6000);
          console.log("FLOW saved-toast",true);
        } catch (error) {
          for (const click of [clickSave,clickRetry]) {
            const receipt=click.data?.receipt;
            const trace=await client.trace({ operationId: receipt.operation_id,afterSeq:0 });
            const spans=(trace.data as any)?.spans || [];
            console.log("FLOW dependency",JSON.stringify(spans.filter((s:any)=>s.span_kind==="dependency_call"&&["settings.storage","settings.api"].includes(s.name)).map((s:any)=>[s.name,s.status==="ok",s.status==="error"])));
            console.log("FLOW input",Boolean((click.data as any)?.outcome?.listenerInvoked),Boolean((click.data as any)?.outcome?.eventDispatched));
          }
          for (const label of ["settings.api","settings.storage"]) {
            const reply=await client.mockList(label);
            const summary=JSON.stringify(reply.data||{}).match(/"(?:call_count|remaining_failures)"\s*:\s*\d+/g);
            console.log("FLOW mock",label,reply.ok,summary?.slice(0,10));
          }
          for (const id of ["save-state-badge","fault-alert","retry-save-btn","retries-label"]) {
            const reply=await client.query({id});
            const flags=JSON.stringify(reply.data||{}).match(/save:(?:saving|fault|saved|idle)|gateway timeout|Injected storage|Attempts: \d+|TypeError|NetworkError|FETCH_ERROR|denied|not available|not found|not defined|unavailable|timeout/gi);
            console.log("FLOW element",id,reply.ok,flags?.slice(0,10));
          }
          throw error;
        }'''))
PY
fi
setpriv --reuid=nobody --regid=nogroup --clear-groups env HOME="$tmp/home" PATH=/opt/qa/bin:/usr/local/bin:/usr/bin:/bin PYTHONDONTWRITEBYTECODE=1 RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null timeout -k 12s 420s python3 -Bu tools/e2e/run-xvfb-e2e.py --app-bin target/release/cavetto-dev-host --cli-bin target/release/cavetto-dev --framework redux --bundle dist/settings-redux.debug.js --mode full --profile debug --out-dir "$tmp/results" 2>&1 |python3 -Bu -c '
import re,sys
for line in sys.stdin:
    if line.startswith("FLOW "):print(line,end="")
    elif line.startswith("XVFB_E2E_PASS:"):print("FLOW XVFB_E2E_PASS")
    elif "run-runtime-suite" in line or "cavetto-test-sdk" in line or "bundle.mjs:" in line:
        print("FLOW at",re.findall(r"[\w-]+\.(?:ts|mjs|js):\d+:\d+",line)[:6])
    elif re.match(r"^(?:AssertionError|TypeError|Error|ModuleNotFoundError|ValueError|ImportError|RuntimeError|FileNotFoundError|PermissionError|ReferenceError):",line):
        print(line.split(":")[0],re.findall(r"saved-toast|wait timed out|not found|denied|Cannot find module|permission|not defined|fault-alert|[A-Z]{3,}(?:_[A-Z]{2,})+|invalid|failed|reload|benchmark|screenshot|capture|assertion|timeout|forbidden|exception|generation|replay|save-btn|ui\.wait|expected|control|socket|scene|mismatch|Runtime|Error|application|Timeout|connect|ENOENT",line)[:24])
    elif re.match(r"^  File ",line):print(line.strip().split("/")[-1][:118])
'
CHECK
