"""Reduce intermediate memory while preserving Reader article identity."""
from feed_stream import REV,L,PATHS,change
from feed_stream_checks import inspect,execute
from delivery import proof,Halt,Invalid,digest,git
from graph import I
import re,subprocess as sp
AUTO_PREPARE=True
ANCHOR='ae312ca73e72d0343738cd69c27368ca3982e114'
PREVIOUS='sdk-init-q1'
GOAL='减少 Reader 的 HTML 和 XHTML 纯文本提取在长文或同级项目很多时的临时内存。保留可见正文、标题和文章标识。'
CONTRACT='仅优化原有投影。逐层遍历，不递归、不先收集全部单词、不一次堆叠全部同级节点。块进出都保留边界，行内不增空格，按 Unicode 空白折叠。保留现有输入映射、RSS 行为、体积限制、读取授权、错误和旧断言。未迁移的 Reader 职责继续人工核对。桌面入口依赖带 linux-file-portal 的组合，单包最小构建旧用例仍失败。'
MSG='perf(reader): stream feed text without buffering every word or sibling'
CHECKS={'linux':('cargo:linux','docker:next','linux:display'),'boundaries':()}

def boundaries(before,after):
    def entries(text):
        return sorted(re.sub(r':\d+ ', ' ',line) for line in text.splitlines() if line.startswith('review REVIEW-LEGACY-Reader '))
    a,b=entries(before),entries(after)
    if len(a)!=7 or a!=b or re.search('(?m)^error ',after):raise Halt('Reader ownership changed')
    return len(b)

def baseline(flow):
    if flow.revision!=REV or flow.original[L]!=sp.check_output(['git','show',REV+':'+L],cwd=flow.stage).decode():
        raise Halt('changed source')
    log=I/'logs/feed-stream-r3-linux.log'
    pre=I/'plans/feed-stream-lab-master/audit'
    post=I/'logs/feed-stream-audit-2141.log'
    trial=inspect(log)
    if not log.read_text().startswith('pinned-source='+REV+'\n'+digest(change(flow.original[L]).encode())+'  '+L+'\n'):
        raise Halt('unexpected comparison')
    boundaries(pre.read_text(),post.read_text())
    profile=I/'logs/picker-original-2146.log'
    failures=[I/'logs'/('feed-stream-r'+str(n)+'-linux.log') for n in (1,2)]
    if (any('native_feed_selection_does_not_require_provider_management_ui ... FAILED' not in f.read_text() for f in failures)
        or any(s not in profile.read_text() for s in ('pinned-source='+REV,'RESULT minimal 101','RESULT desktop 0','feature "linux-file-portal"'))):
        raise Halt('unverified platform comparison')
    return dict(summary='试验逐字节对比 1024 组输入的 2816 个结果，含文章标识及失败。长文 Linux 进程三次峰值 RSS 中位数（KiB）'+str(trial['median_linux_rss_kib'])+
        '。最小配置的选择器阳性用例原版与候选均失败。两者启用相同桌面构建后通过，未修改该断言。旧 Reader 7 条边界提示未增加。',evidence=list(map(proof,[log,pre,post,profile,*failures])))
def context(flow):
    return flow.source(L,350,358)+flow.source(L,555,579)+flow.source('crates/cavetto-host-feeds/src/local.rs',11,33)
def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+flow.source(L,358,430)+flow.source(L,562,651)+'''
说明如何在不改变输出与调用约定时降低临时分配。根据测试需要选择方案，确有阻塞才拒绝。
仅返回 {"siblings":"cursor|collect","whitespace":"defer|collect_words","both_edges":true,"preserve_identity":true,"reject":false,"reason":"依据"}。'''
def transform(original,d):
    if (d.get('reject') is not False or d.get('siblings')!='cursor' or d.get('whitespace')!='defer'
        or d.get('both_edges') is not True or d.get('preserve_identity') is not True):
        raise Invalid('incompatible projection')
    return {L:change(original[L])}
def check(flow,ctx):
    if ctx.name=='linux':
        result,path=execute(flow.stage,flow.revision,'feed-'+ctx.token)
        return dict(passed=True,summary=result,evidence=[proof(path)])
    prior=I/'plans'/(flow.tag+'-worker')/'audit'
    rc,path=flow.execute(ctx,['python3','-B','tools/architecture_check.py','audit','--base',flow.base],timeout=565)
    left=boundaries(prior.read_text(),path.read_text())
    return dict(passed=rc==2,summary=dict(legacy=left,manual=True),evidence=[proof(prior),proof(path)])
