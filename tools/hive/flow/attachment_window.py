"""Observe the packaged sample after a real picker probe on X11 and in Web Preview."""
import json,re,subprocess as sp,shlex
from pathlib import Path
from graph import I,Halt,label
from delivery import proof,replace
from host_checks import run
from attachment_lab import PATHS,REV
from check_settings import DRIVER,TARGETS
NATIVE='''                    window.click(160,342)
                    message=out/'attachment.png'
                    def notice():
                        window.screenshot(str(message))
                        a=Image.open(after).convert('RGB')
                        b=Image.open(message).convert('RGB')
                        change=ImageChops.difference(a,b)
                        # Only check the new text to the right of the old Save button.
                        # The old fake filename would be on the row above.
                        def diff(rect):return sum(change.crop(rect).convert('L').histogram()[33:])
                        return diff((143,365,441,402)),diff((242,326,480,358))
                    until(lambda:notice()[0]>65,'picker feedback under the attachment',timeout=9)
                    pixels,spurious=notice()
                    assert pixels>65 and spurious<12,(pixels,spurious)
                    result(case=case,stage='attachment',notice_pixels=pixels,filename_pixels=spurious)
'''
WEB='''                    target=node('attach-file-btn-pick')
                    r=target['bounds']
                    page.mouse.click(box['x']+r['x']+r['width']/2,box['y']+r['y']+r['height']/2)
                    notice=node('attachment-status',target['revision'])
                    assert notice['frame']>target['frame'] and not errors
                    page.screenshot(path=out/'web-attachment.png')
                    assert not page.evaluate(lookup,{'snapshot':snapshot,'id':'attach-file-btn-name','text':'','after':0})
                    actual=notice.get('name') or notice.get('value') or ''
                    allowed=['File access was denied.','File selection is unavailable on this host.']
                    result(case='web',stage='attachment',match=actual if actual in allowed else None,frame=notice['frame'])
                    assert actual in allowed
'''
def driver():
    s=DRIVER.read_text()
    m='                    # The next-month control sits to the right of the centered label.'
    s=replace(s,m,NATIVE+m)
    m="                    holder=node('schedule-card')['bounds']"
    s=replace(s,m,WEB+m)
    s=replace(s,"sys.path.insert(0,'/next/tools/e2e')","sys.path.insert(0,str(Path(__file__).parent/'tools/e2e'))")
    s=replace(s,"runpy.run_path('/next/tools/e2e/run-web-product.py')","runpy.run_path(str(Path(__file__).parent/'tools/e2e/run-web-product.py'))")
    compile(s,'launch.py','exec')
    return s

def window_check(tag,repo,*,revision=REV):
    if revision!=REV:raise Halt('wrong UI source')
    ident=label('ui-attachment-'+tag)
    log=I/'logs'/(ident+'.log')
    report=I/'logs'/ident
    output='/tmp/'+ident
    if report.exists():raise Halt('new observations need a fresh folder')
    evidence=[]
    pins={}
    for job,key in [('stage','build'),('preview','preview')]:
        path=I/'logs'/('attachment-6f38-'+job+'.log')
        rows=path.read_text().splitlines()
        values=[r for r in rows if re.fullmatch(r'[0-9a-f]{64}  '+key+r'\.sha256',r)]
        if REV not in rows or len(values)!=1:raise Halt('unverified UI inputs')
        pins[key]=values[0]
        evidence.append(proof(path))
    script=r'''
base=/tmp/attachment-6f38-a
(
 cd "$base"
 test "$(cat revision)" = "REVISION"
 printf '%s\n' 'EXPECTED_BUILD' 'EXPECTED_PREVIEW' | sha256sum -c -
 sha256sum -c --quiet build.sha256
 sha256sum -c --quiet preview.sha256
)
chmod 755 "$work"
node tools/build.mjs --all --profile=debug
node tools/tests/test_settings_solid.mjs
node tools/tests/test_uikit_calendar.mjs
mkdir -p target
cp -R "$base"/target/release target/
cp -R "$base"/pkg ./pkg
mkdir "$work/visible"
for p in linux web;do python3 -B tools/package_interactive.py "$p" "$work/visible/实际 样例/$p";done
out=OBSERVED
mkdir "$out"
chown nobody:nogroup "$out"
cat <<'UI_DRIVER_END' >"$work/launch.py"
DRIVER_TEXT
UI_DRIVER_END
chmod 644 "$work/launch.py"
setpriv --reuid=nobody --regid=nogroup --clear-groups env UI_FIXTURE="$work/visible/实际 样例" HOME="$out" PATH=/opt/test/bin:/usr/bin:/bin python3 -B "$work/launch.py" "$out" INPUTS strict
'''.replace('REVISION',REV).replace('EXPECTED_BUILD',pins['build']).replace('EXPECTED_PREVIEW',pins['preview']).replace(
           'OBSERVED',shlex.quote(output)).replace('INPUTS',shlex.quote(TARGETS)).replace('DRIVER_TEXT',driver())
    try:
        run(repo,log,'settings',revision=REV,allowed=PATHS,script=script)
    finally:
        sp.run([I/'run','docker','cp','cavetto-p0:'+output,str(report)],capture_output=True,timeout=32)
    events=json.loads((report/'result.json').read_text())
    seen={(e['case'],e['stage']) for e in events}
    for key in ('default','redux','uikit','web'):
        required=['click']
        if key!='web':required.append('exit')
        if key in ('default','web'):required.extend(['calendar','attachment'])
        if any((key,s) not in seen for s in required):raise Halt('missing visible input for '+key)
    images=sorted(report.glob('*.png'))
    if not {'attachment.png','web-attachment.png'}<={f.name for f in images}:raise Halt('missing capture')
    return dict(passed=True,evidence=[*evidence,proof(log),proof(report/'result.json'),*[proof(p) for p in images]],
                summary=dict(inputs='three packaged X11 CPU launchers and Chromium; no file selected',actions=events))
