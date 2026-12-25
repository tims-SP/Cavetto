"""Run the actual, extracted launchers from outside their installation directory."""
import contextlib,json,os,signal,socket,subprocess as sp,sys,tempfile,time,runpy
from pathlib import Path
from PIL import Image,ImageChops,ImageStat

sys.path.insert(0,'/next/tools/e2e')
from project_x11 import X11,desktop,desktop_env
from project_sdk import until
from playwright.sync_api import sync_playwright
root=Path(os.environ.get('UI_FIXTURE','/tmp/flow-pkg-f701/样例 空间'))
out=Path(sys.argv[1])
OUT=[]
def result(**values):
    OUT.append(values)
    (out/'result.json').write_text(json.dumps(OUT,indent=2))
    print(values,flush=True)

@contextlib.contextmanager
def start(args,cwd,env):
    with sp.Popen(args,cwd=cwd,env=env,stdin=sp.DEVNULL,stdout=sp.DEVNULL,stderr=sp.DEVNULL,start_new_session=True) as p:
        try:yield p
        finally:
            if p.poll() is None:
                os.killpg(p.pid,signal.SIGTERM)
                try:p.wait(timeout=8)
                except sp.TimeoutExpired:
                    os.killpg(p.pid,signal.SIGKILL)
                    p.wait(timeout=5)

def native(temp,case):
    with desktop(temp,os.environ) as env:
        base=desktop_env(env)
        base.update(RUNE_CPU_FIRST="only",VK_DRIVER_FILES="/dev/null")
        cmd=[str(root/'linux/run-interactive.sh')]+([case] if case!='default' else [])
        with start(cmd,temp,base) as p:
            until(lambda: p.poll()!=None or sp.run(['xdotool','search','--onlyvisible','--pid',str(p.pid)],capture_output=True,env=env).returncode==0,'launcher',timeout=50)
            assert p.poll()==None,'launcher exited'
            window=X11(env,p.pid)
            image=out/(case+'.png')
            window.screenshot(str(image))
            def painted():
                window.screenshot(str(image))
                with Image.open(image) as im:
                    return max(ImageStat.Stat(im.convert('RGB')).stddev)>10
            until(painted,'non-blank sample')
            result(case=case,stage='paint',size=list(Image.open(image).size))
            if len(sys.argv)>2:
                x,y=(int(n) for n in json.loads(sys.argv[2])[case])
                window.click(x,y)
                after=out/(case+'-after.png')
                def changed():
                    window.screenshot(str(after))
                    before=Image.open(image).convert('RGB')
                    diff=ImageChops.difference(before,Image.open(after).convert('RGB'))
                    return sum(diff.convert('L').histogram()[33:])
                until(lambda:changed()>5000,'actual visible response',timeout=10)
                result(case=case,stage='click',pixels=changed())
                if case=='default' and len(sys.argv)>3:
                    # The next-month control sits to the right of the centered label.
                    # Verify an actual change on the label, not hover on the control.
                    month=out/'calendar-next.png'
                    window.click(907,205)
                    def month_changed():
                        window.screenshot(str(month))
                        a=Image.open(after).convert('RGB')
                        b=Image.open(month).convert('RGB')
                        return sum(ImageChops.difference(a,b).crop((710,192,879,220)).convert('L').histogram()[45:])
                    until(lambda:month_changed()>65,'visible month changed',timeout=7)
                    result(case=case,stage='calendar',pixels=month_changed())
                    if 'palette' in sys.argv[4:]:
                        window.click(148,113)
                        def area_shown(name,light):
                            path=out/(name+'.png')
                            def measure():
                                window.screenshot(str(path))
                                with Image.open(path) as im:
                                    box=im.convert('L').crop((82,142,460,166))
                                    avg=ImageStat.Stat(box).mean[0]
                                return avg if (avg>155 if light else avg<100) else 0
                            return until(measure,'table header',timeout=9)
                        def moved():
                            path=out/'page-data.png'
                            window.screenshot(str(path))
                            with Image.open(path) as a,Image.open(month) as b:
                                d=ImageChops.difference(a.convert('L'),b.convert('L')).crop((16,138,600,430))
                                return sum(d.histogram()[40:])>3000
                        until(moved,'table mounted')
                        light=area_shown('table-light',True)
                        window.click(50,61)
                        dark=area_shown('table-dark',False)
                        window.click(50,61)
                        restored=area_shown('table-restored',True)
                        assert light-dark>75 and abs(light-restored)<3
                        result(case=case,stage='palette',luminance=[round(x,1) for x in (light,dark,restored)])
            window.close()
            p.wait(timeout=15)
            assert p.returncode==0
            result(case=case,stage='exit',code=p.returncode)

def web(temp):
    lookup=runpy.run_path('/next/tools/e2e/run-web-product.py')['LOOKUP']
    with socket.socket() as s:
        s.bind(('127.0.0.1',0))
        port=s.getsockname()[1]
    env=dict(os.environ,HOME=str(temp))
    with start([sys.executable,str(root/'web/serve-web.py'),str(port)],temp,env) as p:
        def connected():
            assert p.poll() is None,'web bridge exited'
            with socket.socket() as s:return s.connect_ex(('127.0.0.1',port))==0
        until(connected,'bridge listener',timeout=25)
        with sync_playwright() as pw:
            ctx=pw.chromium.launch_persistent_context(str(temp/'browser'),executable_path='/usr/bin/chromium',viewport={'width':1440,'height':1040},args=['--no-sandbox','--disable-dev-shm-usage','--disable-gpu'])
            try:
                page=ctx.new_page()
                errors=[]
                page.on('pageerror',lambda _error:errors.append(1))
                page.goto('http://127.0.0.1:'+str(port)+'/',wait_until='domcontentloaded',timeout=50000)
                page.locator('#cavetto-startup').wait_for(state='hidden',timeout=55000)
                assert page.evaluate('()=>crossOriginIsolated')
                snapshot=page.evaluate_handle("async()=>(await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
                def node(key,after=0):
                    h=page.wait_for_function(lookup,arg={'snapshot':snapshot,'id':key,'text':'','after':after},timeout=10000)
                    try:return h.json_value()
                    finally:h.dispose()
                page.screenshot(path=out/'web.png')
                key='theme-toggle-btn'
                before=node(key)
                bounds=before['bounds']
                box=page.locator('canvas[data-rune-canvas]').bounding_box()
                xy=[box['x']+bounds['x']+bounds['width']/2,box['y']+bounds['y']+bounds['height']/2]
                assert page.evaluate("([x,y])=>document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')",xy)
                page.mouse.click(*xy)
                after=node(key,before['revision'])
                assert after['frame']>before['frame'] and not errors
                page.screenshot(path=out/'web-after.png')
                result(case='web',stage='click',before=before['revision'],after=after['revision'],frame=after['frame'])
                if len(sys.argv)>3:
                    holder=node('schedule-card')['bounds']
                    inner=node('schedule-calendar')['bounds']
                    for axis,size in [('x','width'),('y','height')]:
                        assert holder[axis] <= inner[axis]
                        assert holder[axis]+holder[size]>=inner[axis]+inner[size]
                    b=node('schedule-calendar-next')
                    r=b['bounds']
                    page.mouse.click(box['x']+r['x']+r['width']/2,box['y']+r['y']+r['height']/2)
                    nxt=node('schedule-calendar-month',b['revision'])
                    assert nxt['frame']>b['frame'] and not errors
                    page.screenshot(path=out/'web-month.png')
                    result(case='web',stage='calendar',frame=nxt['frame'],contained=True)
                    if 'palette' in sys.argv[4:]:
                        def click_button(key,expected):
                            target=node(key)
                            bounds=target['bounds']
                            page.mouse.click(box['x']+bounds['x']+bounds['width']/2,box['y']+bounds['y']+bounds['height']/2)
                            next_state=node(expected,target['revision'])
                            assert next_state['frame']>target['frame'] and not errors
                            return next_state
                        click_button('main-tabs-data','audit-pagination-next')
                        click_button('audit-pagination-next','audit-table-row-row-11')
                        page.screenshot(path=out/'web-page2-light.png')
                        click_button('theme-toggle-btn','audit-table-row-row-11')
                        page.screenshot(path=out/'web-page2-dark.png')
                        click_button('theme-toggle-btn','audit-table-row-row-11')
                        click_button('open-dialog-btn','dialog-cancel-btn')
                        page.screenshot(path=out/'web-page2-dialog.png')
                        final=click_button('dialog-cancel-btn','audit-table-row-row-11')
                        page.screenshot(path=out/'web-page2-restored.png')
                        result(case='web',stage='palette',page=2,frame=final['frame'],cancelled=True)
            finally:ctx.close()
failed=[]
for case in ('default','redux','uikit','web'):
    try:
        with tempfile.TemporaryDirectory() as d:
            if case=='web':web(Path(d))
            else:native(Path(d),case)
    except Exception as error:
        import traceback
        failed.append(case)
        result(case=case,stage='error',cause=type(error).__name__,line=[f.lineno for f in traceback.extract_tb(error.__traceback__) if f.filename==__file__][-1])
sys.exit(int(bool(failed)))
