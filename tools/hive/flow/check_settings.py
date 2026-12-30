"""Acceptance of shipped app settings in the same isolated source tree."""
from pathlib import Path
import os,sys,shlex,json,subprocess as sp,hashlib,re
from delivery import proof
from graph import I,Halt,label
from host_checks import run
from agents import git
from settings import REV,PATHS
DRIVER=Path(__file__).with_name('package_checks.py')
TARGETS='{"default":[50,61],"redux":[564,32],"uikit":[78,73]}'
def verify_window(tag,repo,strict=True,*,revision=REV,paths=PATHS,palette=False):
    name=label('ui-'+tag)
    log=I/'logs'/(name+'.log')
    report=I/'logs'/name
    out='/tmp/'+name
    if report.exists():raise Halt('choose a fresh window job')
    runner=DRIVER.read_text()
    script=r'''
test "$(cat /tmp/next-revision)" = REVISION
chmod 755 "$work"
node tools/build.mjs --all --profile=debug
node tools/tests/test_settings_redux.mjs
node tools/tests/test_settings_solid.mjs
node tools/tests/test_uikit_calendar.mjs
mkdir -p target
ln -s /next/target/release target/release
cp -R /next/pkg ./pkg
mkdir "$work/visible"
for p in linux web;do python3 -B tools/package_interactive.py "$p" "$work/visible/实际 样例/$p";done
out=OBSERVED
mkdir "$out"
chown nobody:nogroup "$out"
cat <<'UI_HOST_DRIVER_END' >"$work/launch.py"
DRIVER_TEXT
UI_HOST_DRIVER_END
chmod 644 "$work/launch.py"
setpriv --reuid=nobody --regid=nogroup --clear-groups env UI_FIXTURE="$work/visible/实际 样例" HOME="$out" PATH=/opt/test/bin:/usr/bin:/bin python3 -B "$work/launch.py" "$out" INPUTS STRICT
'''.replace('REVISION',revision).replace('OBSERVED',shlex.quote(out)).replace('INPUTS',shlex.quote(TARGETS)).replace(' STRICT',' strict palette' if palette else ' strict' if strict else '').replace('DRIVER_TEXT',runner)
    try:
        run(repo,log,'settings',revision=revision,allowed=paths,script=script)
    finally:
        sp.run([I/'run','docker','cp','cavetto-p0:'+out,str(report)],capture_output=True,timeout=32)
    events=json.loads((report/'result.json').read_text())
    seen={(row['case'],row['stage']) for row in events}
    if any((case,'click') not in seen for case in ('default','redux','uikit','web')):raise Halt('missing visible click')
    if strict and any((case,'calendar') not in seen for case in ('default','web')):raise Halt('missing calendar action')
    if palette and any((case,'palette') not in seen for case in ('default','web')):raise Halt('missing palette action')
    if any((case,'exit') not in seen for case in ('default','redux','uikit')):raise Halt('launcher did not exit normally')
    image_files=sorted(report.glob('*.png'))
    return dict(passed=True,evidence=[proof(log),proof(report/'result.json'),*[proof(p) for p in image_files]],
                summary=dict(inputs='three actual Linux launchers and browser bridge, X11 CPU and Chromium',actions=events))
if __name__=='__main__':
    print(verify_window(sys.argv[1],I/'verified/settings-trial',strict='--strict' in sys.argv)['summary'])
