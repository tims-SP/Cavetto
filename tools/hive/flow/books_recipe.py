"""Receipt-backed delivery for the observed stale selection in the Books app."""
from books_trial import REV,PATHS,APP,TEST,CASES_ADD,assertions,update,compare
from books_browser import test as web_test
from graph import Halt,I
from delivery import proof,Invalid
from pathlib import Path
from agents import git
import json,subprocess as sp
GOAL='Books 在打开摘录来源时，旧书状态通知不能吞掉选中项。以后来的手选、切换或另一次打开为准，已撤回或不再匹配的来源不能在迟到时恢复。追加新摘录仍优先，定位和导出须一致。'
CONTRACT='FTR-ECO-002。业务选择留在 Books，复用选择作用域、用户输入和现有 books_select 回执。保留解析修订、来源唯一性、索引、键、段落及宿主 matchesCurrent 校验，不能增加正文缓存或宿主协议。'
MSG='fix(books): 区分打开摘录来源期间的刷新和后续手选'
CHECKS={'compiled':('npm:books',),'browser':('docker:next','linux:display')}
def baseline(flow):
    evidence=[]
    for name in CASES_ADD:
        path=I/'logs'/('books-base-'+name+'.log')
        log=path.read_text()
        if name in ('withdraw','retract'):
            if 'PASS Books export selection' not in log:raise Halt('missing negative control')
        else:
            actual,expected=(17,7) if name=='refresh' else (7,17)
            if any(s not in log for s in ('AssertionError','books_export',f'+   index: {actual}',f'-   index: {expected}')):
                raise Halt('not the expected failure')
        evidence.append(proof(path))
    prep=I/'plans'/'books-sim-worker'
    if (prep/'work-sha').read_text().strip()!=flow.revision:raise Halt('unrelated reproduction')
    return dict(summary='4f49412e 编译原版，B 上选 A 的摘录 7 并请求打开 A。中间只改通知时实际选到 17；改选 17、下一条、再从书架打开各自错误回到 7。移除书架目标和撤销摘录列表两组原版对照正确。',evidence=evidence)
def context(flow):
    return '\n'.join(flow.source(APP,*bounds) for bounds in ((182,249),(282,322),(362,395)))+'\n'+flow.source(TEST,45,82)
def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+'''
请确认实现边界，列出需要撤销等待的用户入口、必须保留的来源身份和负例。只返回 {"owner":"Books 或 Host","preserve_refresh":true,"cancel_later_choice":true,"verify_current":true,"reject":false,"reason":"依据和最小修复"}。若需求与契约冲突 reject=true。'''
def transform(original,decision):
    if decision.get('owner')!='Books' or decision.get('reject') is not False or any(decision.get(k) is not True for k in ('preserve_refresh','cancel_later_choice','verify_current')):
        raise Invalid('unresolved source selection')
    return {APP:update(original[APP]),TEST:assertions(original[TEST],CASES_ADD)}
def check(flow,ctx):
    if ctx.name=='browser':
        return web_test(flow.stage,'books-ui-'+ctx.token)
    rc,log=flow.execute(ctx,['bash','-ec','node tools/run-ts.mjs tests/ts/run-books-export.ts && node tools/run-ts.mjs tests/ts/run-foundation-media.ts && npm run typecheck'])
    if rc or 'PASS Books export' not in log.read_text():raise Halt('Books selection failed')
    result=compare(flow.stage,flow.folder/ctx.token)
    result['evidence'].append(proof(log))
    result['summary']['macOS']='compiled selection, exports, media regression and typecheck. Two host representations, false and null.'
    return result
