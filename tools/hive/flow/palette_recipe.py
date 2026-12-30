"""Complete the remaining theme wiring in the sample, not in shared UI components."""
from palette_trial import APP,TEST,PATHS,app,assertions,FIELDS
from delivery import I,Halt,Invalid,verify,proof
from check_settings import verify_window
from pathlib import Path
import json

REV='cee329157d4ad3b8713aac75220f1278da9b2e43'
GOAL='Solid 设置示例切换浅色后，页签、表头、分页与确认弹窗跟随页面。来回切换主题后保留第二页，取消重置保留已保存的环境与重试计数。'
CONTRACT='FTR-UIK-004。只传现有公开的 theme，保持 UI Kit 的公共默认值、分页和重试逻辑。仅涉及示例和编译后场景验收。'
MSG='fix(settings): 让标签、表格、分页和重置弹窗跟随当前主题'
CHECKS={'mac':('npm:settings',),'window':('docker:next','linux:display')}
def baseline(flow):
    import subprocess as sp
    for key in PATHS:
        if sp.check_output(['git','show','da38ef8f1a431c3840844f469716630847e6bfe9:'+key],cwd=flow.stage).decode()!=flow.original[key]:
            raise Halt('unrelated changes in application inputs')
    refs=[]
    for k in (*FIELDS,'status'):
        p=I/'logs'/('palette-header-red-'+k+'.log')
        bad=[v for v in json.loads(p.read_text())['checks'] if not v['passed']]
        expected='dialog follows' if k=='modal' else k+' changes'
        if len(bad)!=1 or expected not in bad[0]['error']:raise Halt('unverified palette regression')
        refs.append(proof(p))
    return dict(summary='五组原版独立断言均失败，分别是标签、表头、下一页按钮、页码文字与重置对话框。行背景通过继承获得，直接断言的是表头。',cases=refs)
def context(flow):
    return '\n'.join(flow.source(APP,*v) for v in [(170,231),(305,344),(359,390)])+'\n'+flow.source(TEST,35,66)
def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+'''
四个组件现有公开 theme 属性均已在试验中确认。给出只改应用侧的方案，返回 {"controls":["tabs","grid","nav","modal"],"theme":"app 或 fixed","retain_page":true,"reject":false,"reason":"说明状态保持、取消与主题归属"}。存在阻塞才 reject=true。'''
def transform(original,decision):
    if decision.get('reject') is not False or decision.get('theme')!='app' or decision.get('retain_page') is not True or sorted(decision.get('controls',[]))!=sorted(FIELDS):
        raise Invalid('unresolved application palette')
    return {APP:app(original[APP]),TEST:assertions(original[TEST],FIELDS)}
def check(flow,ctx):
    if ctx.name=='mac':
        cmd=['bash','-ec','node tools/tests/test_settings_solid.mjs && node tools/tests/test_settings_redux.mjs && npm run typecheck']
        rc,log=flow.execute(ctx,cmd)
        return dict(passed=rc==0,summary=dict(macOS=['actual Solid and Redux scene tests','typecheck']),evidence=[proof(log)])
    return verify_window(ctx.token,flow.stage,revision=ctx.revision,paths=PATHS,palette=True)
