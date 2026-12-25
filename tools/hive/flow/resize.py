"""Restore a reliable real-keyboard assertion. Never manufacture a focus change."""
import json
from delivery import Delivery, proof, I, replace, Halt, Invalid
from browser_check import browser
TARGET='tools/e2e/run-web-runtime-resizable.py'
PATHS=[TARGET]
CHECKS={'opfs':('browser:web',),'indexeddb':('browser:web',)}
GOAL='FTR-UIK-006 正式 Web 分隔条拖动中用键盘切换布局。确保每次反向移焦都确实生效后再继续。'
CONTRACT='仅修改真实测试观测。保留鼠标捕获、35 次上限、Tab、Enter、排序、分页、卸载、尺寸和旧目标不激活断言。禁止直接注入事件、强制改焦点、放松断言或依赖固定休眠。'
MSG='test(web): 等待实际移焦后再发送下一个反向导航键'
REV='6e496ef3a18a5a5faccebba443548cb1ab0dc21c'

def baseline(flow):
    details=[]
    for b in ('OPFS','IndexedDB'):
        key='flow-r2-runtime-resizable-'+b
        path=I/key/'report.json'
        r=json.loads(path.read_text())
        log=I/'logs'/(key+'.log')
        if r.get('candidate')!=flow.revision or r.get('storage')!=b or r.get('passed') is not False or r.get('phase')!='retire-captured-slider' or 'TimeoutError' not in log.read_text():
            raise Halt('missing original failure')
        details.append([proof(path),proof(log)])
    timing=I/'logs/probe-resize-event-one.log'
    if 'settings-runtime-page-size 47 settings-runtime-page-size 48 settings-run-video 49' not in timing.read_text():
        raise Halt('need timing evidence')
    return dict(summary='两种后端的原测试都在按 Enter 后超时，已回到设置首页。单步观测第47、48帧都是旧焦点，49帧才是新焦点。',failures=details,timing=proof(timing))

def context(flow):
    return flow.source(TARGET,27,54)+'\n'+flow.source(TARGET,92,133)

def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+"""
限定只可复用 STATE，在每次按键后等待可核对的变化，给出决策。frame-only 表示只等下一帧，focus-frame 表示同时等下一帧和不同的可见焦点 ID。选择保留每一步证据时 record=true，否则 false。返回 {"gate":"frame-only 或 focus-frame","record":true,"reason":"依据"}。"""

def transform(original,obj):
    if obj.get('gate')!='focus-frame' or not obj.get('reason') or type(obj.get('record'))!=bool:
        raise Invalid('insufficient observation')
    s=original[TARGET]
    s=replace(s,'STATE="""({snapshot,expected,after})=>{','STATE="""({snapshot,expected,after,previous})=>{')
    s=replace(s," return {revision:s.sceneRevision,frame:s.frameSeq,rows,focus:all.find(n=>n.states?.focused)?.id,",
        """ const focus=all.find(n=>n.states?.focused)?.id;
 if(previous&&(s.frameSeq<=previous.frame||!focus||focus===previous.focus))return false;
 return {revision:s.sceneRevision,frame:s.frameSeq,rows,focus,""")
    s=replace(s,"  def state(expected=None,after=0):","  def state(expected=None,after=0,previous=None):")
    s=replace(s,"'expected':expected,'after':after}","'expected':expected,'after':after,'previous':previous}")
    loop="""   # A modifier can advance the frame before Tab moves focus. Wait for both.
   cursor=state()
   for unused in range(35):
    if cursor['focus']=='settings-runtime-split-toggle':break
    page.keyboard.press('Shift+Tab')
    cursor=state(previous={'frame':cursor['frame'],'focus':cursor['focus']})"""
    if obj['record']:loop+="\n    report.setdefault('reverseTab',[]).append({'frame':cursor['frame'],'focus':cursor['focus']})"
    s=replace(s,"""   for unused in range(35):
    if geometry()['focus']=='settings-runtime-split-toggle':break
    page.keyboard.press('Shift+Tab')""",loop)
    return {TARGET:s}

def check(flow,ctx):
    backend={'opfs':'OPFS','indexeddb':'IndexedDB'}[ctx.name]
    evidence=[];counts=[]
    for i in range(3):
        data,notes=browser(flow,ctx,TARGET,backend,i,args=('--candidate',flow.revision))
        if data.get('passed') is not True or data.get('phase')!='Enter-open-current-board' or len(data['steps'])!=32 or data.get('candidate')!=flow.revision:
            raise Halt('real assertions incomplete')
        if 'reverseTab' in data:
            moves=data['reverseTab']
            if not moves or moves[-1]['focus']!='settings-runtime-split-toggle' or any(a['frame']>=b['frame'] or a['focus']==b['focus'] for a,b in zip(moves,moves[1:])):
                raise Halt('focus did not advance')
        counts.append(len(data['steps']))
        evidence.append(notes)
    return dict(passed=True,summary=dict(backend=backend,steps=counts,phase='Enter-open-current-board',real_canvas=True),evidence=evidence)

if __name__=='__main__':
    import resize,sys
    result=Delivery(resize,'resize-q1',REV,local='--integrate-local' in sys.argv).flow.run()
    print(result)
    sys.exit(int(set(result.values())!={'done'}))
