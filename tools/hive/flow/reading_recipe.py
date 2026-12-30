"""Reader All saved reports page state through public feed selection only."""
from reading_lab import REV,PATHS,TEST,APP,assertions,contrast,list_collision,reset
from delivery import Halt,proof,I,Invalid
GOAL='Reader 的 All saved articles 在同名且同 ID 的两个订阅文章之间切换，分别保留原有页码。'
CONTRACT='M4-SOURCE，FTR-ECO-003。仅增强现有编译组件回归 checkAllSaved，复用点击、事件排空、屏幕正文与既有两个来源。禁止修改生产代码、夹具语义、弱化原先断言或声称真实 GUI 输入。'
MSG='test(reader): 验证聚合列表同名文章的翻页进度互不影响'
CHECKS={'controls':('npm:reader-proof',),'types':('npm:reader-check',)}
OK='offline reading passed (compiled component)'
def observed(path,actual,expected):
    text=path.read_text()
    return 'ERR_ASSERTION' in text and "actual: '"+actual+"'" in text and "expected: '"+expected+"'" in text
def baseline(flow):
    files=[I/'logs'/('read-exp2-'+key+'.log') for key in ('origin','only-list','revised','detected')]
    if not all(OK in p.read_text() for p in files[:3]) or not observed(files[3],'north2 end','north2'):
        raise Halt('no control on original revision')
    return dict(summary='原断言能够发现全局共用页码的错误。对只在 All saved 选择时按文章 ID 复用其它源页码的故障，正常版本和故障版本均通过原测试。加入跨源切换后，真实编译组件正确显示 north2，故障版本显示 north2 end。',evidence=[proof(f) for f in files])
def context(flow):
    return '\n'.join([flow.source(TEST,98,108),flow.source(TEST,303,364),flow.source(APP,75,96),flow.source(APP,135,181),flow.source(APP,188,199)])
def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+'''
只选择在 south post-2 前进后，回到“earlier”以前可操作的跨来源反例。按顺序给出此刻的正文、下一篇需要点击的列表序号、再返回原文的列表序号，以及每次点击后的确切正文。只返回 {"before":"正文","picks":[整数,整数],"texts":["正文","正文"],"reason":"区分已有控制与补充断言的原因","reject":false}。若条件不成立 reject=true。'''
def transform(original,d):
    if d.get('reject') is not False or d.get('before')!='south2 end' or d.get('picks')!=[4,5] or d.get('texts')!=['north2','south2 end']:
        raise Invalid('unsupported Reader path')
    return {TEST:assertions(original[TEST])}
def check(flow,ctx):
    if ctx.name=='types':
        rc,log=flow.execute(ctx,['npm','run','typecheck'])
        if rc:raise Halt('typecheck '+log.name)
        return dict(passed=True,summary={'typescript':'tsc --noEmit'},evidence=[proof(log)])
    out=contrast(flow.stage,flow.folder,ctx.token,[('clean',True,None),('shared',True,list_collision),('reset',True,reset)],edited=True)
    paths=[I/r['path'] for n,c,r in out]
    if [c for _,c,r in out]!=[0,1,1] or OK not in paths[0].read_text() or not observed(paths[1],'north2 end','north2') or not observed(paths[2],'south2','south2 end'):
        raise Halt('unexpected controls')
    return dict(passed=True,summary=dict(compiled='debug Reader component',clean='south2 end, north2, south2 end',
        shared='expected north2, got north2 end',lost='expected south2 end, got south2'),evidence=[r for _,_,r in out])
