"""Reproduce the Linux Redux request in a private checkout without altering the shared host."""
import os,subprocess as sp,sys,re,json
from delivery import Delivery,proof,replace,Halt,Invalid,I
from agents import digest,save

REV='c38a9e18aec306f98d5d33cdb2fc54f96f0bf396'
TARGET='tools/e2e/run-xvfb-e2e.py'
PATHS=[TARGET]
CHECKS={'mac':(), 'native':('docker:next','desktop:x11')}
GOAL='Linux Xvfb 复用现有调试宿主，让 settings-redux 的受控依赖真正参与故障和重试。'
CONTRACT='FTR-DEV-008、FTR-DEV-007。只修正启动时框架路由。保留 UIKit、Solid、Release 行为，所有原断言、20 次重放、不改变超时，不以普通障碍代替真实依赖消费。'
MSG='fix(e2e): 保留 Redux 框架标识以启用原生受控依赖'
OLD='app_fw = "solid" if framework in ("uikit", "redux") else framework'
NEW='app_fw = "solid" if framework == "uikit" else framework'

def baseline(flow):
    a=I/'logs/flow-redux-untouched.log'
    b=I/'logs/flow-redux-probe-1.log'
    if ('saved-toast' not in a.read_text() or not all(s in b.read_text() for s in
        ('FLOW nativeInput true','FLOW dependency []','call_count":0','Attempts: 2','save:fault'))
        or OLD not in flow.original[TARGET]):raise Halt('recheck baseline')
    return dict(summary='未修改的 Redux 在保存重试 6 秒后仍等不到 saved-toast。隔离观察两次 listener 触发，尝试 2 次，无依赖 span，call_count 为 0，remaining_failures 仍为 1。',observations=[proof(a),proof(b)])

def context(flow):
    return '\n'.join(flow.source(*v) for v in [(TARGET,232,248),(TARGET,452,460),
         ('tools/e2e/run-cross-platform-e2e.py',52,57),('crates/cavetto-dev-host/src/lib.rs',1808,1818),
         ('shared/scene.js',784,794),('tests/ts/run-live-intervention-and-replay-e2e.ts',147,174)])

def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+"""
决定在 Xvfb 启动参数中框架应怎样对应才能保持其他入口并启用现有契约。若这处修改违反现有测试或无法解决则选择 reject=true。仅返回 {"solid":"solid 或 redux","uikit":"solid 或 uikit","redux":"solid 或 redux","reject":false,"reason":"依据具体接线简述"}。"""
def transform(original,decision):
    if (decision.get('reject') is not False or not isinstance(decision.get('reason'),str)
        or [decision.get(k) for k in ('solid','uikit','redux')]!=['solid','solid','redux']):
        raise Invalid('unresolved framework mapping')
    return {TARGET:replace(original[TARGET],OLD,NEW)}

def check(flow,ctx):
    if ctx.name=='mac':
        rc,log=flow.execute(ctx,[sys.executable,'-B','-m','unittest','tools.tests.test_xvfb_renderer','-v'])
        text=log.read_text()
        count=re.search(r'Ran (\d+) tests',text)
        if rc or not count or not text.strip().endswith('OK'):raise Halt('launcher regression '+log.name)
        return dict(passed=True,summary={'macOS':int(count[1])},evidence=[proof(log)])
    cmd=r'''set -euo pipefail
test "$(cat /tmp/next-revision)" = "$1"
tmp=$(mktemp -d /tmp/flow-xvfb.XXXXXXXX); chmod 755 "$tmp"
trap 'rm -rf "$tmp"' EXIT
for p in apps packages shared tests dist renderers assets platforms tsconfig.json package*.json node_modules target; do ln -s /next/"$p" "$tmp/$p"; done
mkdir "$tmp/tools"
for p in tools/*; do if [ "$p" != tools/e2e ];then ln -s /next/"$p" "$tmp/$p";fi;done
cp -a tools/e2e "$tmp/tools/"
cd "$tmp"
test "$(sha256sum tools/e2e/run-xvfb-e2e.py|cut -d' ' -f1)" = "$2"
cat >tools/e2e/run-xvfb-e2e.py
test "$(sha256sum tools/e2e/run-xvfb-e2e.py|cut -d' ' -f1)" = "$3"
echo "SOURCE $1 $3"
sha256sum target/release/cavetto-dev-host target/release/cavetto-dev dist/{settings-redux,settings-solid,uikit-showcase}.debug.js
for case in redux solid uikit redux; do
  bundle="dist/settings-$case.debug.js"
  if [ "$case" = uikit ];then bundle=dist/uikit-showcase.debug.js;fi
  sub=$(mktemp -d -p "$tmp"); chown nobody:nogroup "$sub"
  echo "BEGIN $case"
  setpriv --reuid=nobody --regid=nogroup --clear-groups env HOME="$sub" PATH=/opt/qa/bin:/usr/local/bin:/usr/bin:/bin PYTHONDONTWRITEBYTECODE=1 RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null timeout -k 12s 340s python3 -Bu tools/e2e/run-xvfb-e2e.py --app-bin target/release/cavetto-dev-host --cli-bin target/release/cavetto-dev --framework "$case" --bundle "$bundle" --mode full --profile debug --uikit-renderer cpu --out-dir "$sub/out" 2>&1 | python3 -Bu -c '
import sys,re
for line in sys.stdin:
    if line.startswith("XVFB_E2E_PASS:"):print("COMPLETED")
    elif re.match(r"^(Error|TypeError|AssertionError|RuntimeError|ModuleNotFoundError):",line):print("FAIL",line.split(":")[0],re.findall("saved-toast|ui.wait|reloadApp|not found|failed|timeout|fault-alert",line)[:5])
    elif "run-xvfb-e2e.py" in line:print(re.findall(r"line \d+",line)[:1])
'
  python3 -B - "$sub/out" "$case" <<'PY'
import json,sys,pathlib
target=pathlib.Path(sys.argv[1])
case=sys.argv[2]
p,=target.glob('linux-*-'+case+'-full.json')
r=json.loads(p.read_text())
assert r['platform']=='linux' and r['mode']=='full' and r['framework']==case
assert r['schema']=='cavetto-standard-suite/v2' and r['execution_mode']=='native-window' and r['frame_capture_ok'] is True
assert r['t4_gpu_present_latency_ms'] is None
s=r['scenario_replay'] or {}
if case!='uikit':
    assert s['replays']==20 and s['events_recorded']>0 and r['host_benchmark']['steps']==20
else:
    assert r['os_smoke']['compositor_e2e']['requested_renderer']=='cpu'
print('OBSERVATION '+json.dumps(dict(framework=case,frame=True,replays=s.get('replays',0),events=s.get('events_recorded',0))))
PY
done'''
    raw=(flow.stage/TARGET).read_bytes()
    log=flow.folder/(ctx.token+'-x11.log')
    with log.open('xb') as out:
        rc=sp.run([I/'run','dx','bash','-ec',cmd,'--',ctx.revision,digest(flow.original[TARGET].encode()),digest(raw)],input=raw,stdout=out,stderr=sp.STDOUT,timeout=1510).returncode
    text=log.read_text()
    results=[json.loads(line[12:]) for line in text.splitlines() if line.startswith('OBSERVATION ')]
    if rc or text.count('COMPLETED')!=4 or [r['framework'] for r in results]!=['redux','solid','uikit','redux']:raise Halt('native regression '+log.name)
    return dict(passed=True,summary={'linux-x11':results},evidence=[proof(log)])

if __name__=='__main__':
    import redux
    candidate=Delivery(redux,sys.argv[1],REV,stage='redux-q1',origin='redux-q1' if '--recheck' in sys.argv else None,local='--integrate-local' in sys.argv)
    results=candidate.flow.run()
    print(results)
    sys.exit(int(set(results.values())!={'done'}))
