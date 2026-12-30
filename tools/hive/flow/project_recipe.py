"""Keep development-kit preflight aligned with Foundation as actually shipped."""
from graph import I,Halt
from delivery import proof,Invalid
from project_lab import A,T,E,MODULES,REV,PATHS,changes
from project_host import kit
GOAL='Web 开发启动器在构建和创建运行目录之前检查已发行 Foundation 两个静态依赖是否存在且非空。'
CONTRACT='M1-CI / M2-WORKER。打包阶段已包含所需模块。复用启动器已有 webFile，不改变 native 分支、视频检测和启动协议。扩充 Node 对照、开发套件指纹和真实安装后端到端夹具。测试不得写入提供的套件。'
MSG='fix(dev): check Foundation dependencies before starting a Web Preview project'
CHECKS={'source':('npm:cli',),'installed':('docker:next','linux:display')}
def baseline(flow):
    log=I/'logs/project-b-red.log'
    data=log.read_text()
    if ('# fail 1' not in data or 'not ok 7 - Web preflight requires Foundation dependencies' not in data or
        'cavetto-local-file.js' not in data or any(name in flow.original[A] for name in MODULES)):
        raise Halt('missing CLI control')
    f=(flow.stage/'platforms/web/cavetto-foundation.js').read_text()
    if not all('from "./'+name+'"' in f for name in MODULES):raise Halt('different Foundation imports')
    return dict(summary='只改 Node 的缺文件夹具，原启动器 12 项中失败 1 项。它越过缺失的 board-item-intake、builtin-access，先报之后的 local-file 缺失。新发布套件已包含两项。',evidence=[proof(log)])
def context(flow):
    return '\n'.join([flow.source(A,13,47),flow.source(A,361,379),flow.source(T,133,157),
      flow.source(E,22,42),flow.source(E,484,528),
      flow.source('platforms/web/cavetto-foundation.js',1,14),flow.source('tools/package_web.py',27,32),
      flow.source('tools/package_core.py',12,22)])
def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+'''
上方是变更前代码。请设计修正方案，尚未生成补丁。当前交付只涉及已被发行的 Foundation 直接依赖。列出要加入的模块 (文件名，不含路径)，选择已有校验函数，并给出测试要求。仅在目标方案存在阻塞时 reject=true。
仅返回 {"modules":["cavetto-xxx.js"],"where":"webFile|session_start","reject_missing":true,"reject_empty":true,"test_installed_copy":true,"preserve_native":true,"reject":false,"reason":"理由及对照"}。'''
def transform(original,d):
    if (d.get('reject') is not False or d.get('where')!='webFile' or
        sorted(d.get('modules',[]))!=sorted(MODULES) or
        not all(d.get(k) is True for k in ['reject_missing','reject_empty','test_installed_copy','preserve_native'])):
        raise Invalid('wrong kit plan')
    return changes(original)
def check(flow,ctx):
    if ctx.name=='installed':return kit(flow.stage,ctx.token)
    rc,log=flow.execute(ctx,['bash','-ec','node --test --test-reporter=tap tools/tests/test_project_dev.mjs && python3 -B -m unittest tools.tests.test_package_interactive tools.tests.test_package_core && npm run typecheck'],timeout=490)
    return dict(passed=rc==0 and '# pass 12' in log.read_text(),evidence=[proof(log)],summary=dict(
        source='12 project tests including missing and empty JS, core and interactive packaging, workspace typecheck'))
