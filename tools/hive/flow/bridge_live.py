"""Test packaged ARM64 Core and Settings bridges with browser input and the included CLI."""
from graph import I,Halt,label
from pathlib import Path
import json,shlex,subprocess as sp
from host_checks import run
from delivery import proof,replace
from preview_assets import PATHS
DRIVER=Path(__file__).with_name('package_checks.py')
STAGE=r'''
chmod 755 "$work"
node tools/build.mjs --all --profile=debug
node tools/build.mjs --all --profile=release
cd /tmp/rune-4f49-a
sha256sum --check build.sha256
sha256sum --check preview.sha256
cd "$work"
mkdir target
ln -s /tmp/rune-4f49-a/target/release target/release
ln -s /next/target/debug target/debug
cp -R /tmp/rune-4f49-a/pkg ./pkg
root="$work/实际 预览"
mkdir "$root"
python3 -B tools/package_interactive.py web "$root/web"
python3 -B - "$root/core" <<'CORE_STAGE_END'
from pathlib import Path
from tools.package_core import stage
import sys
stage(Path(sys.argv[1]),'web')
CORE_STAGE_END
echo "HOST $(uname -m)"
sha256sum "$root/core/bin/cavetto-web-bridge" "$root/web/cavetto-web-bridge"
cmp "$root/core/bin/cavetto-web-bridge" target/debug/cavetto-web-bridge
cmp "$root/web/cavetto-web-bridge" target/release/cavetto-web-bridge
out=DEST_PATH
mkdir "$out"
cp "$root/core/README.txt" "$out/core.txt"
cp "$root/web/README.txt" "$out/interactive.txt"
python3 -B "$root/web/serve-web.py" --help >"$out/help.txt"
grep -F 'Keep the Linux aarch64 bridge running.' "$out/core.txt"
grep -F 'Web Preview for Linux aarch64.' "$out/interactive.txt"
grep -F 'Linux aarch64 Web Preview bridge on loopback.' "$out/help.txt"
chown nobody:nogroup "$out"
cat >verify.py <<'HOST_DRIVER'
DRIVER_SOURCE
HOST_DRIVER
setpriv --reuid=nobody --regid=nogroup --clear-groups env UI_FIXTURE="$root" HOME="$out" PATH=/opt/test/bin:/usr/bin:/bin python3 -B "$work/verify.py" "$out"
'''
CHECK_CORE=r'''
with tempfile.TemporaryDirectory() as d:
    web(Path(d))
with tempfile.TemporaryDirectory() as d:
    with socket.socket() as s:
        s.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1)
        s.bind(('127.0.0.1',8788))
        s.listen(1)
    env=dict(os.environ,HOME=d,XDG_DATA_HOME=d)
    with start([str(root/'core/start')],d,env) as proc:
        def connected():
            assert proc.poll() is None,'Core bridge exited'
            with socket.socket() as s:return s.connect_ex(('127.0.0.1',8788))==0
        until(connected,'Core bridge listener',timeout=25)
        with sync_playwright() as pw:
            browser=pw.chromium.launch_persistent_context(str(Path(d)/'browser'),executable_path='/usr/bin/chromium',viewport={'width':1440,'height':1040},args=['--disable-dev-shm-usage','--disable-gpu'])
            try:
                page=browser.new_page()
                errors=[]
                def on_error(e):
                    errors.append(type(e).__name__)
                    print('Core page error',str(e)[:240],flush=True)
                page.on('pageerror',on_error)
                page.on('response',lambda r:print('Core HTTP',r.status,r.url.split('?')[0][:96],flush=True) if r.status>=400 else None)
                response=page.goto('http://127.0.0.1:8788/',wait_until='domcontentloaded',timeout=40000)
                assert response.ok
                page.locator('#cavetto-startup').wait_for(state='hidden',timeout=60000)
                page.locator('canvas[data-rune-canvas]').wait_for(state='visible',timeout=15000)
                assert not errors and page.evaluate('()=>crossOriginIsolated')
                lookup=runpy.run_path(str(Path(__file__).parent/'tools/e2e/run-web-product.py'))['LOOKUP']
                snapshot=page.evaluate_handle("async()=>(await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
                def visible(key,after=0):
                    h=page.wait_for_function(lookup,arg={'snapshot':snapshot,'id':key,'text':'','after':after},timeout=15000)
                    try:return h.json_value()
                    finally:h.dispose()
                first=visible('nav-books')
                bounds=first['bounds']
                box=page.locator('canvas[data-rune-canvas]').bounding_box()
                xy=[box['x']+bounds['x']+bounds['width']/2,box['y']+bounds['y']+bounds['height']/2]
                assert page.evaluate("([x,y])=>document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')",xy)
                page.screenshot(path=out/'core.png')
                page.mouse.click(*xy)
                after=visible('book-count',first['revision'])
                assert after['frame']>first['frame'] and not errors
                page.screenshot(path=out/'core-books.png')
                result(case='core',stage='canvas',status=response.status,before=first['revision'],after=after['revision'],frame=after['frame'])
            except Exception:
                print('Core startup',page.locator('body').inner_text()[:550],flush=True)
                page.screenshot(path=out/'core-failed.png')
                raise
            finally:browser.close()
'''
def validate(stage,revision,tag,*,compiled=False,allowed=PATHS):
    dest=I/'logs'/label(tag)
    if dest.exists():raise Halt('reuse of host evidence')
    log=dest.with_suffix('.log')
    out='/tmp/'+tag
    text=DRIVER.read_text()
    body,sep,_=text.partition('\nfailed=[]')
    if not sep:raise Halt('missing driver')
    body=body.replace("'/next/tools/e2e'","str(Path(__file__).parent/'tools/e2e')").replace("'/next/tools/e2e/run-web-product.py'","str(Path(__file__).parent/'tools/e2e/run-web-product.py')")
    script=STAGE.replace('DEST_PATH',shlex.quote(out)).replace('DRIVER_SOURCE',body+CHECK_CORE)
    if compiled:
        script=script.replace('sha256sum --check preview.sha256','sha256sum --check preview.sha256\nsha256sum --check debug.sha256')
        script=script.replace('ln -s /next/target/debug','ln -s /tmp/rune-4f49-a/target/debug')
    try:run(stage,log,'bridge',revision=revision,allowed=allowed,script=script)
    finally:
        sp.run([I/'run','docker','cp','cavetto-p0:'+out,str(dest)],capture_output=True,timeout=60)
    events=json.loads((dest/'result.json').read_text())
    if any(k in log.read_text() for k in ('Core page error','Core HTTP 404','Core startup')):raise Halt('unexpected startup failure')
    if [(e['case'],e['stage']) for e in events]!=[('web','click'),('core','canvas')]:raise Halt('missing packaged launch')
    return dict(passed=True,evidence=[proof(log),*[proof(x) for x in sorted(dest.iterdir()) if x.is_file()]],
        summary=dict(target='real Linux ARM64, packaged browser samples, Core Debug bridge, staged WASM and Release bridge from 4f49412e',actions=events))
