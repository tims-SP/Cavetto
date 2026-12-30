"""Approved visual-state repair. The selected strategy can never supply executable text."""
import sys,os,re,tempfile,subprocess as sp,json
from pathlib import Path
from graph import I,Halt
from agents import git,digest,Invalid
from delivery import proof,replace,updated
from host_checks import run
REV='f7012e7475ff1a1cad8b43ccbea28ec6762edd96'
R='apps/settings-redux/App.tsx'
S='apps/settings-solid/App.tsx'
TR='tools/tests/test_settings_redux.mjs'
TS='tools/tests/test_settings_solid.mjs'
PATHS=[R,S,TR,TS]
CHECKS={'mac':('npm:settings',),'desktop':('docker:next','linux:display')}
GOAL='保持 Redux 和 Solid 示例原有业务、重试和输入行为。深浅主题标题与控件清晰，日历能完整容纳，默认窗口背景填满。'
CONTRACT='应用使用现有调色板和 UI Kit 组件。不改全局主题、宿主、场景、默认窗口宽度或启动参数。保留原始测试，验证两次切换及原始状态。'
MSG='fix(settings): 让标题和控件跟随主题并为日历保留完整宽度'

THEME_TEST="""   if (field === 'telemetry') {
     const root = () => ctx.__L70.node('settings-redux-root').attrs;
     const dark = root().color;
     assert.ok(dark && dark !== root().background, 'provide a foreground for the Redux heading');
     for (const mode of ['light', 'dark']) {
       await event('theme-toggle-btn');
       assert.equal(root().theme, mode);
       assert.equal(root().color === dark, mode === 'dark');
       assert.notEqual(root().color, root().background);
       for (const id of ['reset-btn', 'race-mode-btn']) {
         assert.equal(ctx.__L70.node(id).attrs.color, root().color, id + ' follows the active foreground');
       }
     }
     assert.equal(requests.length, 0);
   }
"""
CALENDAR_TEST="""   if (field === 'endpoint') {
     const calendar = () => ctx.__L79.node('schedule-calendar').attrs;
     const month = ctx.__L79.node('schedule-calendar-month').text;
     const dark = calendar().background;
     await event('theme-toggle-btn');
     assert.notEqual(calendar().background, dark, 'calendar follows the light palette');
     assert.equal(calendar().background, ctx.__L79.node('schedule-card').attrs.background);
     await event('schedule-calendar-next');
     assert.notEqual(ctx.__L79.node('schedule-calendar-month').text, month);
     await event('theme-toggle-btn');
     assert.equal(calendar().background, dark);
     await event('schedule-calendar-prev');
     assert.equal(ctx.__L79.node('schedule-calendar-month').text, month);
   }
"""
def tests(original):
    return {k:replace(original[k],'  try{\n','  try{\n'+body) for k,body in [(TR,THEME_TEST),(TS,CALENDAR_TEST)]}

def add_theme(src,theme,components):
    fields='|'.join(components)
    def update(match):
        line=match.group(0)
        if 'theme=' in line or re.match(r'\s+theme=',src[match.end():]):return line
        pieces=line.split('id="')
        if len(pieces)!=2:raise Halt('unexpected control shape')
        start,end=pieces[1].split('"',1)
        indent=pieces[0].split('\n')[-1]
        sep='\n'+indent if '\n' in pieces[0] else ' '
        return pieces[0]+'id="'+start+'"'+sep+'theme={'+theme+'}'+end
    return re.sub(r'<(?:'+fields+r')\s+id="[^"]+"[^\n]*',update,src)

def transform(original,obj):
    if (obj.get('root')!='palette' or obj.get('calendar')!='intrinsic' or obj.get('controls')!='existing-theme'
        or obj.get('reject') is not False or not isinstance(obj.get('reason'),str) or not obj['reason'].strip()):
        raise Invalid('unresolved proposal')
    out=tests(original)
    a=replace(original[R],'<column id="settings-redux-root" padding={16} gap={12} background={palette().background}>',
              '''<column
      id="settings-redux-root"
      theme={snap().theme}
      background={palette().background}
      color={palette().foreground}
      width="full"
      height="full"
      padding={16}
      gap={12}
    >''')
    out[R]=add_theme(a,'snap().theme',['Badge','Field','Select','Input','Switch','Button','Alert','Toast'])
    s=original[S]
    prefix='          <column width={260} gap={10}>\n'
    before,slice_=s.split(prefix)
    card,after=slice_.split('          </column>\n',1)
    if 'schedule-card' not in card or 'schedule-calendar' not in card:raise Halt('different layout')
    natural=''.join(line[2:] for line in card.splitlines(keepends=True))
    out[S]=add_theme(before+natural+after,'theme()',['Field','Select','Input','Checkbox','Switch','Calendar','Alert','Toast','Button'])
    return out

def original():
    repo=I/'verified/settings-q1'
    if git(repo,'rev-parse','HEAD')!=REV:raise Halt('different base')
    return {p:sp.check_output(['git','show',REV+':'+p],cwd=repo).decode() for p in PATHS}

def red():
    repo=I/'verified/settings-q1'
    if git(repo,'status','--porcelain'):raise Halt('stage changed')
    for name,body in tests(original()).items():
        # Probe the unmodified app with only the proposed test delta.
        log=I/'logs'/('flow-ui-red-'+Path(name).stem+'.log')
        with tempfile.NamedTemporaryFile('w',dir=repo/'tools/tests',suffix='.mjs') as f,log.open('xb') as out:
            f.write(body);f.flush()
            ret=sp.run(['node',f.name],cwd=repo,stdout=out,stderr=sp.STDOUT,timeout=120)
        print(name,ret.returncode,flush=True)
        if ret.returncode==0:raise Halt('baseline already passed')
    if git(repo,'status','--porcelain'):raise Halt('unexpected changes')

def baseline(flow):
    red=[]
    for name,marker in [(TR,'provide a foreground for the Redux heading'),(TS,'calendar follows the light palette')]:
        log=I/'logs'/('flow-ui-red-'+Path(name).stem+'.log')
        if marker not in log.read_text() or 'AssertionError' not in log.read_text():raise Halt('missing red evidence')
        red.append(proof(log))
    screen=I/'flow-package-direct3'
    evidence=[proof(screen/name) for name in ('default.png','redux.png','redux-after.png','result.json')]
    return dict(summary='在 Linux arm64 X11 960×680 的两个真实发布包中，Redux 右下背景从 y=404 变为纯白，深色标题近黑，切到浅色后两个轮廓按钮文字不可辨。Solid 日历宽 268，外列 260，右侧突出卡片并被裁切。两组新增独立断言在原版确实失败。',red=red,screens=evidence)

def context(flow):
    return '\n'.join(flow.source(*v) for v in [(R,82,110),(S,174,198),(S,289,306),
        ('packages/ui-kit/solid/base.tsx',99,114),('packages/ui-kit/solid/base.tsx',294,303),
        ('packages/ui-kit/solid/calendar.tsx',282,305),('packages/ui-kit/tokens.ts',129,146),
        ('packages/ui-kit/tokens.ts',167,180)])
def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+"""
选择可移除冗余状态、复用现有方案且能真实验证的策略。root 选择 palette 使用已有前景色和主题、铺满窗口，或保持旧值 keep。calendar 选择 intrinsic 直接让原 Card 包裹固定 268 的日历并按内容测量，或 fixed 加宽列。controls 选择 existing-theme 将应用主题传给控件，或 global 改全局默认。任一项违反契约选 reject=true。仅返回 {"root":"palette 或 keep","calendar":"intrinsic 或 fixed","controls":"existing-theme 或 global","reject":布尔,"reason":"依据与实际验证风险"}。"""
def check(flow,ctx):
    if ctx.name=='mac':
        rc,log=flow.execute(ctx,['bash','-ec','node tools/tests/test_settings_solid.mjs && node tools/tests/test_settings_redux.mjs && node tools/tests/test_uikit_calendar.mjs && npm run typecheck'])
        if rc:raise Halt('application regression '+log.name)
        return dict(passed=True,summary={'macOS':['settings solid','settings redux','UI Kit calendar','typecheck']},evidence=[proof(log)])
    from check_settings import verify_window
    return verify_window(ctx.token,flow.stage)
if __name__=='__main__' and sys.argv[1:] == ['red']:red()
