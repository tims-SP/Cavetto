"""Constrain project initialization to exclusively owned paths and installed-package controls."""
from sdk_init_lab import REV,PATHS,A,T,tests
from sdk_init_change import transform as cli
from delivery import proof,git,digest,Invalid
from graph import Halt,I
import subprocess as sp

ANCHOR=REV
PREVIOUS='reader-session-q1'
AUTO_PREPARE=True
GOAL='新建应用时，模板缺失或为空不得留下目录。常规写入故障后用原路径重试，已有目录和用户自己写入的内容得到保留。'
CONTRACT='M3-SDK。沿用公开 CLI、独占 mkdir 与独占文件创建，保留文件和成功输出。正常异常撤回本次写入并报告残留，禁止递归删除。以外部项目实际安装的 npm 包为验收对象。覆盖普通本地编辑和短写，不承诺并发恶意替换、强制中断或断电原子性。'
MSG='fix(sdk): allow project creation to retry after an interrupted write'
CHECKS={'source':('npm:cli',),'installed':('npm:sdk',)}
def baseline(flow):
    if git(flow.stage,'merge-base',ANCHOR,flow.revision)!=ANCHOR:raise Halt('different ancestry')
    for k in PATHS:
        if flow.original[k]!=sp.check_output(['git','show',ANCHOR+':'+k],cwd=flow.stage).decode():
            raise Halt('SDK files changed')
    red=I/'logs/sdk-init-red-2129.log'
    green=I/'logs/sdk-init-green-2130.log'
    for f,src in [(red,flow.original[A]),(green,cli(flow.original[A]))]:
        text=f.read_text()
        if 'pinned-source='+ANCHOR+'\n' not in text or any(digest(value.encode())+'  '+path+'\n' not in text for path,value in [(A,src),(T,tests(flow.original[T]))]):
            raise Halt('SDK trial inputs differ')
    if ('Incomplete project blocks retry: partial' not in red.read_text() or 'APP_SDK_ARCHIVE_PASS:' in red.read_text()
        or 'APP_SDK_ARCHIVE_PASS:' not in green.read_text() or '# pass 12' not in green.read_text()):
        raise Halt('no installed control')
    return dict(summary='相同的外部安装包测试，在原 CLI 写 tsconfig 时注入失败会留下目录。隔离修正已验证三字节后失败、普通后期失败、用户编辑与草稿、空目录、缺少和空模板、原路径重试，并运行既有安装和构建流程。',evidence=[proof(red),proof(green)])
def context(flow):
    return (flow.source(A,55,69)+flow.source(T,14,39)+flow.source('packages/cavetto-sdk/README.md',7,23)
        +flow.source('tools/sdk-package-contract.mjs',16,51)+flow.source('tools/package-sdk.mjs',36,61))
def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+flow.source(A,68,114)+flow.source(T,532,565)+'''
只处理 init 的普通写入故障与恢复。结合材料选择根目录所有权、拒绝不完整模板的时机、失败清理策略和验收。若目标不能安全达成则 reject。仅返回 {"root":"exclusive|merge","template":"before_mkdir|after_mkdir","rollback":"owned_unchanged|whole","test_packed":true,"reject":false,"reason":"说明"}。'''
def transform(original,d):
    if (d.get('reject') is not False or d.get('root')!='exclusive' or d.get('template')!='before_mkdir'
        or d.get('rollback')!='owned_unchanged' or d.get('test_packed') is not True):raise Invalid('unsafe SDK change')
    return {A:cli(original[A]),T:tests(original[T])}
def check(flow,ctx):
    if ctx.name=='installed':
        rc,log=flow.execute(ctx,['env','npm_config_offline=true','npm','run','test:app-sdk'],timeout=650)
        return dict(passed=rc==0 and 'APP_SDK_ARCHIVE_PASS:' in log.read_text(),evidence=[proof(log)],
                    summary=dict(consumer='offline pack, external install, fault injection and retry, edited project, existing directory, debug and release, guides and VM scene'))
    rc,log=flow.execute(ctx,['bash','-ec','npm run typecheck && node --test --test-reporter=tap tools/tests/test_sdk_build.mjs'],timeout=380)
    return dict(passed=rc==0 and '# pass 12' in log.read_text() and '# fail 0' in log.read_text(),evidence=[proof(log)],
                summary=dict(source='workspace tsc including CLI and consumer, 12 SDK build checks'))
