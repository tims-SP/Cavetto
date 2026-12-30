"""Bind a fresh Reader session and typed OPML actions. Exercise real dialog choices."""
from delivery import proof,digest,git,Invalid
from graph import I,Halt
from reader_session import F,U,T,R,S,PATHS as CORE,CREATES,ROOT,change
from reader_checks import SCRIPT,result,legacy
from desktop_pending import site_change,SITE
from host_checks import run
from intent_lab import EXPECTED
import subprocess as sp,sys

AUTO_PREPARE=True
PREVIOUS='registration-q2'
ANCHOR='96bc2c4be049d825cbe68ec9698415b7c32a3b8d'
REV=ANCHOR
PATHS=(*CORE,SITE)
GOAL='让 Reader 的文件选择、订阅预览和进行中的读取明确属于本次安装，并让每个 OPML 操作仅携带它需要的数据。保留未确认导入的取消语义和逐次原生确认。'
CONTRACT='FTR-ECO-003 与 CTR-APP-ECOSYSTEM-ARCH。保留 FeedRequest 的公开路径、trait、对外签名、输入来源、已绘制目标、代次和版本检查。安装后的宿主能力保持可用，交互状态从新会话开始。不得把文件名、选择标识或清单内容放入诊断。不得放宽权限、审批或更改存储格式、业务规则、架构策略。只给桌面对话验收补充断言，不改变原先预期。'
MSG='refactor(reader): isolate installation state and bind OPML inputs to their actions'
CHECKS={'linux':('cargo:linux','docker:next'),'contract':()}

def baseline(flow):
    if git(flow.stage,'merge-base',ANCHOR,flow.revision)!=ANCHOR:raise Halt('wrong Reader baseline')
    for k in PATHS:
        if sp.check_output(['git','show',ANCHOR+':'+k],cwd=flow.stage).decode()!=flow.original[k]:raise Halt('reader input changed')
    linux=I/'logs/reader-session-b-linux.log'
    site=I/'logs/desktop-gestures-b-x11.log'
    before=I/'plans/reader-session-lab-master/audit'
    after=I/'logs/reader-session-b-audit.log'
    result(linux)
    legacy(before.read_text(),after.read_text())
    for f,data in ((linux,change(flow.original)),(site,{SITE:site_change(flow.original[SITE])})):
        text=f.read_text()
        if not text.startswith('pinned-source='+ANCHOR+'\n') or any(digest(v.encode())+'  '+k+'\n' not in text for k,v in data.items()):
            raise Halt('unrelated Reader experiment')
    if EXPECTED[0]+' ... ok' not in site.read_text():raise Halt('missing site evidence')
    return dict(summary='同一组输入文件的两份隔离验证。其一通过 31 个 Rust 测试、外部 API 消费者和两个 TS 场景，两个刻意互换确认步骤的副本失败。feed.rs 原 3 条新增声明提示消失，另一解析库 7 条不变。其二验证允许访问、放弃撤销、确认撤销。完整候选需联合重跑。',evidence=list(map(proof,[linux,site,before,after])))

def context(flow):
    return (flow.source(ROOT+'lib.rs',36,46)+flow.source(ROOT+'workspace.rs',418,436)+
        flow.source(ROOT+'feed/resources.rs',13,44)+flow.source(ROOT+'feed/resources.rs',74,104)+
        flow.source(ROOT+'feed/opml.rs',88,157)+flow.source('apps/foundation/feed-reader.tsx',248,269)+
        flow.source(SITE.removesuffix('/tests.rs')+'.rs',238,267))

def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+flow.source(F,38,158)+flow.source(F,364,497)+flow.source(U,129,183)+'''
以上为原实现。确定请求绑定与安装时的状态归属。原生确认功能是否可用描述宿主能力，不能作为许可。给出 OPML 确认和导出各需要的数据，不改应用消息。最后一次允许答复对应同一站点切换按钮，需核对其当时的作用。若有阻塞则 reject=true。只返回 JSON
{"session":"fresh 或 reuse","requests":"typed 或 generic","confirm":["字段名"],"export":["字段名"],"keep_native_availability":true,"log_selected_data":false,"keep_public_path":true,"last_site_action":"revoke 或 grant","reject":false,"reason":"依据和必测负例"}'''
def transform(original,obj):
    if (obj.get('session')!='fresh' or obj.get('requests')!='typed' or sorted(obj.get('confirm',[]))!=['catalog','token']
        or obj.get('export')!=['name'] or obj.get('keep_native_availability') is not True or obj.get('log_selected_data') is not False
        or obj.get('keep_public_path') is not True or obj.get('last_site_action')!='revoke'
        or obj.get('reject') is not False or not obj.get('reason')):raise Invalid('unresolved Reader boundary')
    return {**change(original),SITE:site_change(original[SITE])}

def audit_delta(flow,log):
    return legacy((I/'plans'/(flow.tag+'-worker')/'audit').read_text(),log.read_text())

def check(flow,ctx):
    if ctx.name=='linux':
        log=flow.folder/(ctx.token+'-reader.log')
        run(flow.stage,log,'reader',revision=flow.revision,allowed=(*PATHS,*CREATES),script=SCRIPT)
        summary=dict(result(log),platform='Linux Xvfb real grant, keep grant on cancelled removal, revoke after confirmation',limits=['no physical mobile devices','no live subscription service'])
    else:
        rc,log=flow.execute(ctx,[sys.executable,'-B','tools/docs_catalog.py','--check'])
        f,s,r,u=[(flow.stage/k).read_text() for k in (F,S,R,U)]
        if (rc or 'pub use request::FeedRequest;' not in f or 'struct FeedRequest' in f or 'struct Feed {' in f
            or 'payload:' in r or 'self.feed.for_next_generation()' not in u or 'self.resources.for_next_generation()' not in s):
            raise Halt('session scope mismatch')
        summary={'catalog':'checked','scope':list((*PATHS,*CREATES))}
    return dict(passed=True,summary=summary,evidence=[proof(log)])
